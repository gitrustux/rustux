// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// The block device protocol (step 12, docs/DRIVERS.md): what a disk
// driver serves and a filesystem uses. A block device is published to
// devmgr (RX_DM_OP_PUBLISH_BLOCK in <rustux/device.h>); clients get a
// connection with RX_DM_OP_CONNECT_BLOCK and send requests on it.
//
// Request: rx_block_req_t, then (WRITE) the data. Reply: rx_block_reply_t,
// then (READ) the data, or (GET_INFO) an rx_block_info_t, or (ATTACH_VMO)
// a u32 vmoid. status is 0 or a negative errno: EINVAL (bad op or field),
// ERANGE (blocks past the end), EROFS (write to a read-only device), EIO.
//
// Partitions (step 13) are block devices of their own, served by the
// disk's driver (<rustux/blockdev.h> does this for every driver): `parent`
// names the disk and `start` is where the partition begins on it.

#ifndef RUSTUX_BLOCK_H
#define RUSTUX_BLOCK_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#include <stdint.h>

#define RX_BLOCK_FLAG_READONLY  1u
#define RX_BLOCK_FLAG_REMOVABLE 2u
#define RX_BLOCK_FLAG_PARTITION 4u   // a partition of `parent`
#define RX_BLOCK_FLAG_GPT       8u   // a disk with a GPT (a partition: from a GPT)
#define RX_BLOCK_FLAG_MBR       16u  // a disk with an MBR partition table (a partition: from one)

typedef struct {
    char name[32];          // ram0, nvme0n1, ...
    uint64_t block_count;
    uint32_t block_size;    // bytes, a power of two >= 512
    uint32_t flags;         // RX_BLOCK_FLAG_*
    char driver[32];        // the program serving it
    char model[48];         // what the device says it is
    // Partition table data (zeros if none)
    char label[72];         // GPT partition name (UTF-8)
    uint8_t type_guid[16];  // GPT partition type (an MBR type: in type_guid[0])
    uint8_t guid[16];       // disk: GPT disk GUID; partition: its unique GUID (on-disk byte order)
    char parent[32];        // partition: the disk it is on
    uint64_t start;         // partition: first block on the parent
    uint32_t number;        // partition: its number (1 = first entry)
    uint32_t reserved;
} rx_block_info_t;

typedef struct {
    uint32_t txid;
    uint32_t op;            // RX_BLOCK_OP_*
    uint64_t block;         // first block
    uint32_t count;         // blocks
    uint32_t vmoid;         // READ_VMO / WRITE_VMO / DETACH_VMO
    uint64_t vmo_offset;    // bytes into the VMO
} rx_block_req_t;

typedef struct {
    uint32_t txid;
    int32_t status;
} rx_block_reply_t;

// Reply: rx_block_info_t
#define RX_BLOCK_OP_GET_INFO   1
// Reply: count * block_size bytes (at most RX_BLOCK_MAX_IO)
#define RX_BLOCK_OP_READ       2
// Request data: count * block_size bytes (at most RX_BLOCK_MAX_IO)
#define RX_BLOCK_OP_WRITE      3
// Everything written so far is on the medium when this returns
#define RX_BLOCK_OP_FLUSH      4
// Request: one handle, a VMO. Reply: u32 vmoid for READ_VMO/WRITE_VMO,
// which move data between the device and the VMO without copying it
// through the channel (any size)
#define RX_BLOCK_OP_ATTACH_VMO 5
#define RX_BLOCK_OP_READ_VMO   6
#define RX_BLOCK_OP_WRITE_VMO  7
#define RX_BLOCK_OP_DETACH_VMO 8
#define RX_BLOCK_OP_RESCAN     9   // re-read the partition table (whole disks only): unchanged partitions stay, even open; EBUSY if one that changes or goes is open
// A write-locked disk (the NVMe driver: its disks are read-only unless
// the installer, step 20, unlocks them or the kernel command line has
// nvme=rw) takes writes from now until its driver ends. Root only; the
// request data is RX_BLOCK_ALLOW_WRITE_WORDS. On the disk or a partition:
// the whole disk is unlocked.
#define RX_BLOCK_OP_ALLOW_WRITE 10
#define RX_BLOCK_ALLOW_WRITE_WORDS "allow writes"

// Most data in one READ or WRITE through the channel
#define RX_BLOCK_MAX_IO 32768u

#ifdef __cplusplus
}
#endif

#endif
