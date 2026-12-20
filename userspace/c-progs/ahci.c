// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// ahci: SATA disks on an AHCI controller (2026-12-11, LB6; docs/DRIVERS.md
// "AHCI"). The desktop PC's two AMD SATA controllers (1022:43f6), and
// QEMU's ich9-ahci (the q35 machine's own).
//
// Every port with an ATA disk is served (as sata0, sata1... with their
// partitions sata0p1...; sda stays the USB sticks'), all from this one
// process (<rustux/blockdev.h> takes several disks), one command at a time
// in command slot 0. READ/WRITE DMA EXT (LBA48; READ/WRITE DMA for older
// disks), FLUSH CACHE EXT; 512-byte and 4 KiB logical sectors. ATAPI
// (CD/DVD drives) and port multipliers are named and left alone. Disks
// on fixed ports are writable, as virtio's are: only NVMe disks are
// write-locked (the laptop's Windows disk, step 20).
//
// Spec: "Serial ATA AHCI 1.3.1" (3.1 the HBA, 3.3 a port, 4.2 the
// command list and table, 10.1.2 the start); ATA8-ACS (IDENTIFY DEVICE,
// the DMA commands).

#include <errno.h>
#include <rustux/blockdev.h>
#include <rustux/driver.h>
#include <rustux/process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

// HBA registers
#define CAP      0x00
#define GHC      0x04
#define IS       0x08
#define PI       0x0C
#define VS       0x10
#define CAP2     0x24
#define BOHC     0x28
#define GHC_AE   (1u << 31)
#define GHC_IE   (1u << 1)
#define CAP_S64A (1u << 31)

// Port registers (port p at 0x100 + 0x80 * p)
#define P_CLB  0x00
#define P_CLBU 0x04
#define P_FB   0x08
#define P_FBU  0x0C
#define P_IS   0x10
#define P_IE   0x14
#define P_CMD  0x18
#define P_TFD  0x20
#define P_SIG  0x24
#define P_SSTS 0x28
#define P_SCTL 0x2C
#define P_SERR 0x30
#define P_CI   0x38

#define CMD_ST  (1u << 0)
#define CMD_SUD (1u << 1)
#define CMD_POD (1u << 2)
#define CMD_FRE (1u << 4)
#define CMD_FR  (1u << 14)
#define CMD_CR  (1u << 15)
#define TFD_ERR 0x01
#define TFD_DRQ 0x08
#define TFD_BSY 0x80
#define IS_TFES (1u << 30)

#define SIG_ATA   0x00000101u
#define SIG_ATAPI 0xEB140101u
#define SIG_PM    0x96690101u

#define ATA_READ_DMA      0xC8
#define ATA_READ_DMA_EXT  0x25
#define ATA_WRITE_DMA     0xCA
#define ATA_WRITE_DMA_EXT 0x35
#define ATA_FLUSH         0xE7
#define ATA_FLUSH_EXT     0xEA
#define ATA_IDENTIFY      0xEC

#define DATA_SIZE (128u * 1024u)   // the largest transfer (one PRD entry)
#define MAX_PORTS 32

struct port {
    int n;
    volatile uint8_t *r;       // its registers
    rx_dma_buf_t mem;          // command list (0), received FISes (1024), command table (2048)
    uint64_t sectors;
    uint32_t sector_size;
    int lba48, flush_ext, ready;
    char model[48];
};

static const char *where = "?";
static rx_handle_t dev, irq;
static volatile uint8_t *abar;
static int polling, low_dma;
// The wired interrupt (INTx): the controller holds the line up while a
// port's PxIS is set, so the driver clears the ports' PxIS (keeping what
// it saw on its own) and then IS before the ack
static int intx;
static struct port ports[MAX_PORTS];
static rx_dma_buf_t data;       // one buffer: one command at a time

static uint32_t rd(uint32_t o) { return *(volatile uint32_t *)(abar + o); }
static void wr(uint32_t o, uint32_t v) { *(volatile uint32_t *)(abar + o) = v; }
static uint32_t prd(struct port *p, uint32_t o) { return *(volatile uint32_t *)(p->r + o); }
static void pwr(struct port *p, uint32_t o, uint32_t v) { *(volatile uint32_t *)(p->r + o) = v; }

static void sleep_ms(long ms) {
    struct timespec ts = { ms / 1000, (ms % 1000) * 1000000 };
    nanosleep(&ts, 0);
}

// Time limits are by the clock, not by counting sleeps: a sleep of 1 ms
// lasts a tick where the tick is longer (riscv64: 10 ms)
static uint64_t now_ms(void) { return rx_clock_get_monotonic() / 1000000; }

// Wait until (reg & mask) == want, at most ms; 0 or -ETIMEDOUT
static int wait_port(struct port *p, uint32_t reg, uint32_t mask, uint32_t want, long ms) {
    uint64_t start = now_ms();
    while ((prd(p, reg) & mask) != want) {
        if (now_ms() - start >= (uint64_t)ms) return -ETIMEDOUT;
        sleep_ms(1);
    }
    return 0;
}

static int port_stop(struct port *p) {
    pwr(p, P_CMD, prd(p, P_CMD) & ~CMD_ST);
    if (wait_port(p, P_CMD, CMD_CR, 0, 500) < 0) return -ETIMEDOUT;
    pwr(p, P_CMD, prd(p, P_CMD) & ~CMD_FRE);
    return wait_port(p, P_CMD, CMD_FR, 0, 500);
}

static int port_start(struct port *p) {
    // (the device not busy first: 10.3.1)
    if (wait_port(p, P_TFD, TFD_BSY | TFD_DRQ, 0, 1000) < 0) return -ETIMEDOUT;
    pwr(p, P_CMD, prd(p, P_CMD) | CMD_FRE);
    pwr(p, P_CMD, prd(p, P_CMD) | CMD_ST);
    return 0;
}

// COMRESET (10.4.2): when the link is not up or a command failed badly
static void port_reset(struct port *p) {
    port_stop(p);
    uint32_t sctl = prd(p, P_SCTL) & ~0xFu;
    pwr(p, P_SCTL, sctl | 1);
    sleep_ms(2);
    pwr(p, P_SCTL, sctl);
    wait_port(p, P_SSTS, 0xF, 3, 1000);
    pwr(p, P_SERR, 0xFFFFFFFFu);
    pwr(p, P_IS, 0xFFFFFFFFu);
}

// One command in slot 0: a register FIS with `cmd`, LBA and count, `bytes`
// moved through the data buffer (to the disk when `write`). 0, -EIO or
// -ETIMEDOUT.
static int issue(struct port *p, uint8_t cmd, uint64_t lba, uint32_t count, uint32_t bytes, int write, uint32_t timeout_ms) {
    volatile uint32_t *hdr = (volatile uint32_t *)p->mem.va;
    volatile uint8_t *ct = p->mem.va + 2048;
    uint64_t ctba = p->mem.pa + 2048;
    memset((void *)ct, 0, 128 + 16);
    // the command FIS (H2D register, 5.5.1)
    ct[0] = 0x27;
    ct[1] = 0x80;            // C: a command
    ct[2] = cmd;
    ct[4] = (uint8_t)lba;
    ct[5] = (uint8_t)(lba >> 8);
    ct[6] = (uint8_t)(lba >> 16);
    ct[7] = 0x40;            // device: LBA
    ct[8] = (uint8_t)(lba >> 24);
    ct[9] = (uint8_t)(lba >> 32);
    ct[10] = (uint8_t)(lba >> 40);
    ct[12] = (uint8_t)count;
    ct[13] = (uint8_t)(count >> 8);
    if (cmd == ATA_READ_DMA || cmd == ATA_WRITE_DMA) ct[7] |= (uint8_t)((lba >> 24) & 0xF);
    uint32_t prdtl = 0;
    if (bytes) {
        volatile uint32_t *prdt = (volatile uint32_t *)(ct + 128);
        prdt[0] = (uint32_t)data.pa;
        prdt[1] = (uint32_t)(data.pa >> 32);
        prdt[2] = 0;
        prdt[3] = (bytes - 1) | (1u << 31);
        prdtl = 1;
    }
    hdr[0] = 5u | (write ? 1u << 6 : 0) | prdtl << 16;   // CFL 5 dwords
    hdr[1] = 0;
    hdr[2] = (uint32_t)ctba;
    hdr[3] = (uint32_t)(ctba >> 32);
    pwr(p, P_IS, 0xFFFFFFFFu);
    rx_dma_barrier();
    pwr(p, P_CI, 1);
    uint32_t seen = 0;
    uint64_t start = now_ms();
    while (prd(p, P_CI) & 1) {
        if ((prd(p, P_IS) | seen) & IS_TFES) break;
        if (polling) {
            sleep_ms(1);
        } else if (intx) {
            int r = rx_drv_wait_irq_unacked(irq, 100);
            if (r < 0) polling = 1;
            uint32_t pis = prd(p, P_IS);
            seen |= pis;
            if (pis) pwr(p, P_IS, pis);
            // The other ports are idle (one command at a time) and nothing
            // reads their events, but a raised one would hold the line up
            for (int n = 0; n < MAX_PORTS; n++)
                if (ports[n].r && &ports[n] != p && prd(&ports[n], P_IS)) pwr(&ports[n], P_IS, prd(&ports[n], P_IS));
            wr(IS, rd(IS));
            if (r > 0) rx_interrupt_ack(irq);
        } else {
            int r = rx_drv_wait_irq(irq, 100);
            if (r < 0) polling = 1;
            wr(IS, rd(IS));
        }
        if (now_ms() - start >= timeout_ms) {
            fprintf(stderr, "ahci %s: port %d: command %#x timed out (TFD %#x, IS %#x)\n", where, p->n, cmd, prd(p, P_TFD), prd(p, P_IS));
            port_reset(p);
            port_start(p);
            return -ETIMEDOUT;
        }
    }
    rx_dma_barrier();
    uint32_t is = prd(p, P_IS) | seen, tfd = prd(p, P_TFD);
    pwr(p, P_IS, is);
    if ((is & IS_TFES) || (tfd & TFD_ERR)) {
        fprintf(stderr, "ahci %s: port %d: command %#x at %llu failed (TFD %#x, error %#x, SERR %#x)\n", where, p->n, cmd, (unsigned long long)lba, tfd, (tfd >> 8) & 0xFF, prd(p, P_SERR));
        // (the port stops on an error: started again, 6.2.2.1)
        port_stop(p);
        pwr(p, P_SERR, 0xFFFFFFFFu);
        port_start(p);
        return -EIO;
    }
    return 0;
}

static int op_read(void *ctx, uint64_t block, uint32_t count, void *buf) {
    struct port *p = ctx;
    uint32_t bytes = count * p->sector_size;
    int r = issue(p, p->lba48 ? ATA_READ_DMA_EXT : ATA_READ_DMA, block, count, bytes, 0, 30000);
    if (r < 0) return r;
    memcpy(buf, (const void *)data.va, bytes);
    return 0;
}

static int op_write(void *ctx, uint64_t block, uint32_t count, const void *buf) {
    struct port *p = ctx;
    uint32_t bytes = count * p->sector_size;
    memcpy((void *)data.va, buf, bytes);
    return issue(p, p->lba48 ? ATA_WRITE_DMA_EXT : ATA_WRITE_DMA, block, count, bytes, 1, 30000);
}

static int op_flush(void *ctx) {
    struct port *p = ctx;
    return issue(p, p->flush_ext ? ATA_FLUSH_EXT : ATA_FLUSH, 0, 0, 0, 0, 60000);
}

// An ATA string: byte pairs swapped, the padding trimmed
static void ata_string(char *out, size_t cap, const volatile uint16_t *w, int words) {
    char s[96];
    int n = 0;
    for (int i = 0; i < words && n + 2 < (int)sizeof s; i++) {
        s[n++] = (char)(w[i] >> 8);
        s[n++] = (char)(w[i] & 0xFF);
    }
    while (n && (s[n - 1] == ' ' || s[n - 1] == 0)) n--;
    int st = 0;
    while (st < n && s[st] == ' ') st++;
    snprintf(out, cap, "%.*s", n - st, s + st);
}

// Set a port up and identify its disk: 1 if there is an ATA disk to serve
static int port_setup(struct port *p, rx_handle_t bti) {
    uint32_t ssts = prd(p, P_SSTS);
    if ((ssts & 0xF) != 3) {
        // (a link may need the spin-up bit and a COMRESET: 10.1.2)
        pwr(p, P_CMD, prd(p, P_CMD) | CMD_SUD | CMD_POD);
        if ((ssts & 0xF) == 1 || (ssts & 0xF) == 0) {
            if (wait_port(p, P_SSTS, 0xF, 3, 20) < 0) port_reset(p);
        }
        if ((prd(p, P_SSTS) & 0xF) != 3) return 0;   // nothing connected
    }
    if (port_stop(p) < 0) {
        fprintf(stderr, "ahci %s: port %d does not stop\n", where, p->n);
        return 0;
    }
    if (rx_dma_alloc(bti, 4096, low_dma, &p->mem) < 0) {
        fprintf(stderr, "ahci %s: port %d: no DMA memory\n", where, p->n);
        return 0;
    }
    pwr(p, P_CLB, (uint32_t)p->mem.pa);
    pwr(p, P_CLBU, (uint32_t)(p->mem.pa >> 32));
    pwr(p, P_FB, (uint32_t)(p->mem.pa + 1024));
    pwr(p, P_FBU, (uint32_t)((p->mem.pa + 1024) >> 32));
    pwr(p, P_SERR, 0xFFFFFFFFu);
    pwr(p, P_IS, 0xFFFFFFFFu);
    pwr(p, P_CMD, prd(p, P_CMD) | CMD_FRE);
    // the device's signature comes with its first D2H FIS
    if (wait_port(p, P_TFD, TFD_BSY | TFD_DRQ, 0, 3000) < 0) {
        port_reset(p);
        if (wait_port(p, P_TFD, TFD_BSY | TFD_DRQ, 0, 5000) < 0) {
            fprintf(stderr, "ahci %s: port %d: the device stays busy (TFD %#x)\n", where, p->n, prd(p, P_TFD));
            return 0;
        }
    }
    uint32_t sig = prd(p, P_SIG);
    if (sig == SIG_ATAPI) {
        printf("ahci %s: port %d: a CD/DVD drive (ATAPI): not supported yet\n", where, p->n);
        return 0;
    }
    if (sig == SIG_PM) {
        printf("ahci %s: port %d: a port multiplier: not supported yet\n", where, p->n);
        return 0;
    }
    if (sig != SIG_ATA) {
        printf("ahci %s: port %d: unknown device (signature %#x)\n", where, p->n, sig);
        return 0;
    }
    pwr(p, P_IE, 0x7D0000FFu);   // completions and errors
    if (port_start(p) < 0) {
        fprintf(stderr, "ahci %s: port %d does not start\n", where, p->n);
        return 0;
    }
    p->sector_size = 512;
    memset((void *)data.va, 0, 512);
    if (issue(p, ATA_IDENTIFY, 0, 0, 512, 0, 5000) < 0) {
        fprintf(stderr, "ahci %s: port %d: IDENTIFY DEVICE failed\n", where, p->n);
        return 0;
    }
    volatile uint16_t *id = (volatile uint16_t *)data.va;
    ata_string(p->model, sizeof p->model, id + 27, 20);
    p->lba48 = (id[83] >> 10) & 1;
    p->flush_ext = (id[83] >> 13) & 1;
    p->sectors = p->lba48 ? ((uint64_t)id[100] | (uint64_t)id[101] << 16 | (uint64_t)id[102] << 32 | (uint64_t)id[103] << 48)
                          : ((uint64_t)id[60] | (uint64_t)id[61] << 16);
    // logical sectors larger than 512 bytes (word 106 bit 12; words 117-118 in 16-bit words)
    if ((id[106] & 0xC000) == 0x4000 && (id[106] & (1u << 12))) {
        uint32_t words = (uint32_t)id[117] | (uint32_t)id[118] << 16;
        if (words == 2048) p->sector_size = 4096;
        else if (words != 256) {
            printf("ahci %s: port %d: %s has %u-byte sectors: not supported\n", where, p->n, p->model, words * 2);
            return 0;
        }
    }
    if (!p->sectors) {
        printf("ahci %s: port %d: %s reports no sectors\n", where, p->n, p->model);
        return 0;
    }
    if (!(id[49] & (1u << 8))) {
        printf("ahci %s: port %d: %s has no DMA: not supported\n", where, p->n, p->model);
        return 0;
    }
    p->ready = 1;
    return 1;
}

static int fail(const char *what) {
    fprintf(stderr, "ahci %s: %s\n", where, what);
    return 1;
}

int main(int argc, char **argv) {
    rx_malloc_commit(1); // a system service: memory committed when mapped (step F1)
    if (argc > 1) where = argv[1];
    dev = rx_drv_device();
    if (!dev) return fail("started without a device (devmgr starts this driver)");
    rx_pci_bar_t bar;
    abar = rx_drv_map_bar(dev, 5, &bar);
    if (!abar) return fail("cannot map BAR 5 (the AHCI registers)");
    rx_handle_t bti;
    if (rx_drv_bti(dev, &bti) < 0) return fail("no BTI");
    // the firmware's hold given up (10.6), AHCI mode on
    if ((rd(CAP2) & 1) && (rd(BOHC) & 1)) {
        wr(BOHC, rd(BOHC) | (1u << 1));
        uint64_t t = now_ms();
        while ((rd(BOHC) & 1) && now_ms() - t < 25) sleep_ms(1);
        sleep_ms(10);
        t = now_ms();
        while ((rd(BOHC) & (1u << 4)) && now_ms() - t < 2000) sleep_ms(1);
    }
    wr(GHC, rd(GHC) | GHC_AE);
    uint32_t cap = rd(CAP), pi = rd(PI), vs = rd(VS);
    low_dma = !(cap & CAP_S64A);
    if (rx_dma_alloc(bti, DATA_SIZE, low_dma, &data) < 0) return fail("no DMA memory");
    rx_drv_bus_master(dev, 1);
    uint32_t mode = 0;
    if (rx_drv_interrupt(dev, RX_DEV_IRQ_ANY | RX_DEV_IRQ_OR_INTX, 0, &irq, &mode) < 0) polling = 1;
    else intx = mode == RX_DEV_IRQ_INTX;
    wr(IS, 0xFFFFFFFFu);
    if (!polling) wr(GHC, rd(GHC) | GHC_IE);
    printf("ahci %s: AHCI %x.%x, %u ports (implemented %#x), %u command slots%s%s\n", where, vs >> 16, (vs >> 8) & 0xFF, (cap & 0x1F) + 1, pi,
           ((cap >> 8) & 0x1F) + 1, low_dma ? ", 32-bit DMA" : "", polling ? ", polling" : intx ? ", INTx" : "");

    int served = 0, found = 0;
    for (int n = 0; n < MAX_PORTS; n++) {
        if (!(pi & (1u << n))) continue;
        struct port *p = &ports[n];
        p->n = n;
        p->r = abar + 0x100 + 0x80 * n;
        if (!port_setup(p, bti)) continue;
        found++;
        rx_block_info_t info = { 0 };
        strcpy(info.name, "sata#");
        info.block_count = p->sectors;
        info.block_size = p->sector_size;
        strcpy(info.driver, "ahci");
        snprintf(info.model, sizeof info.model, "%s", p->model);
        rx_blockdev_ops_t *ops = malloc(sizeof *ops);
        *ops = (rx_blockdev_ops_t){ op_read, op_write, op_flush };
        int r = rx_blockdev_publish(ops, p, &info, DATA_SIZE / p->sector_size, 0);
        if (r < 0) {
            fprintf(stderr, "ahci %s: port %d: cannot publish the disk: %s\n", where, n, strerror(-r));
            continue;
        }
        served++;
        printf("ahci %s: port %d: %s, %llu MiB (%u-byte sectors%s) as %s\n", where, n, p->model,
               (unsigned long long)(p->sectors * p->sector_size >> 20), p->sector_size, p->lba48 ? ", LBA48" : "", info.name);
    }
    // the status line devmgr keeps (FoxLabs AI0)
    if (!served) {
        printf("ahci %s: status: ready no-disks%s\n", where, found ? " (none served)" : "");
        // (nothing to serve: wait, so devmgr does not take the end for a crash)
        for (;;) sleep_ms(3600 * 1000);
    }
    printf("ahci %s: status: ready %d disk%s\n", where, served, served == 1 ? "" : "s");
    return rx_blockdev_run();
}
