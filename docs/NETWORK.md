# Networking

Rustica's network: card drivers in userspace, one network service (`netd`)
with the TCP/IP stack, `ip` and `ping` (`NETWORK.md` in the planning
documents, step D1), POSIX sockets for programs, C and Rust (`nc`,
`ss`, `std::net`; step D2), DHCP, DNS and `curl` over HTTPS (step D3),
Intel's e1000e cards with IPv6 beside IPv4 (step D4), Intel's
I225/I226 2.5 GbE cards (igc, 2026-11-25), the SSH server
and the firewall (step D5), and the desktop's network settings (step D6).

```
  ping, ip, ss ──/svc/net──────┐                    ┌── virtio-net 00:02.0 (eth0)
                               netd (smoltcp) ──/svc/netdev──┤
  socket() ────/svc/netsock────┘ interfaces, ARP,   └── e1000e 00:03.0 (eth1)
  (C library)   + data sockets   IPv4, IPv6, ICMP,
                                 TCP, UDP, routes,
                                 DHCP, SLAAC, lo
```

The kernel has no network code. A driver only moves Ethernet frames; netd
owns the interfaces, their addresses and routes, and every socket.

## Drivers: /svc/netdev

devmgr starts a network driver from `/etc/drivers` like any PCI driver
(`DRIVERS.md`):

```
1af4:1000   /bin/virtio-net     # transitional virtio-net (QEMU's default)
1af4:1041   /bin/virtio-net     # modern-only (disable-legacy=on)
8086:10d3   /bin/e1000e         # Intel 82574L (QEMU's -device e1000e)
8086:0d4f   /bin/e1000e         # Intel I219-V, and the other I217/I218/I219s
8086:15f3   /bin/igc            # Intel I225-V, the I226s, the Killer E3100 (3100)
8086:10c9   /bin/igc            # Intel 82576 (QEMU's -device igb): igc's test card
```

The driver connects to `/svc/netdev`, which netd publishes, and keeps
trying every half second until netd is there (and again whenever netd
goes away: `svc restart netd` loses nothing but the running changes). The
protocol is `<rustux/netdev.h>`: each message is `rx_netdev_msg_t { u32
op; u32 a; }` and its data.

| Op | Direction | `a` | Data |
|----|-----------|-----|------|
| `HELLO` 1 | driver → netd, first | MTU | `rx_netdev_hello_t`: MAC address, link (1 up), driver name and PCI slot (`"virtio-net 00:03.0"`) |
| `FRAME` 2 | both ways | — | one Ethernet frame without the FCS, at most `RX_NETDEV_MAX_FRAME` (1518) bytes |
| `LINK` 3 | driver → netd | 1 up, 0 down | — |

A frame per message is simple and fast enough for now (a shared ring
between driver and netd can come later without changing netd's stack). A
driver drops frames it cannot queue; TCP sends them again.

### virtio-net

`/bin/virtio-net BDF` (`c-progs/virtio-net.c`): virtio 1.0 over PCI
(modern registers; the transitional device's are the same), features
`VERSION_1`, `MAC` and `STATUS` only: no checksum or segmentation
offloads, netd computes everything. A receive queue and a transmit queue
of 64 buffers of 2 KiB (the 12-byte virtio-net header, then the frame).
Interrupts by MSI-X vector 0 on a thread that drains the receive queue
(and polling every millisecond if there is no MSI-X); the link status is
read every second. The main thread reads netd's channel and transmits.

### e1000e (step D4)

`/bin/e1000e BDF` (`c-progs/e1000e.c`): Intel's PCI Express gigabit
cards with the e1000e register set: the 82574L that QEMU emulates
(`-device e1000e`), and the I217, I218 and I219 built into laptop and
desktop chipsets (their IDs are in `/etc/drivers`). A reset, the MAC
address from the receive-address registers (or the NVM through `EERD`),
legacy descriptor rings of 256 for each direction with 2 KiB buffers,
broadcast and every multicast address taken (IPv6's neighbour discovery
needs them), the FCS stripped by the card and added on sending. MSI on a
thread that drains the receive ring (polling without it); the link
(`STATUS.LU`) on the link-change interrupt and every second. **Tested in
QEMU only:** on the I219 of a laptop the PHY may first need waking from
its low-power state (ULP) and the LANPHYPC toggle that Linux's e1000e
does; that is for the laptop session.

### igc (2026-11-25)

`/bin/igc BDF` (`c-progs/igc.c`): Intel's 2.5 GbE cards, the I225 and
I226 (and the Killer E3100, `8086:3100`, an I225 on gaming laptops such
as the test laptop), and the 82576 that QEMU emulates as `-device igb`,
whose queue registers and advanced descriptors are the same. A device
reset (`CTRL.DEV_RST` on the I225, `CTRL.RST` on the 82576), the PHY
woken and auto-negotiation restarted over `MDIC`, the MAC address from
`RAL0`/`RAH0`, one receive and one transmit queue of 256 advanced
descriptors with 2 KiB buffers, broadcast and all multicast taken. MSI on
a thread (polling every millisecond besides); the link and its speed (10,
100, 1000 or 2500 Mbit/s) from `STATUS`. On the I225 (2026-11-25, after
the laptop showed `NO-CARRIER` with a cable in): a PHY reset
(`CTRL.PHY_RST`, then `PHPM.RST_COMPL`), the PHY power management
register `PHPM` (0x0E14) cleared of go-link-disconnect, the 1000 and
2500 limits and ULP, which the firmware or Windows can leave set (Linux
and the BSDs clear `GO_LINKD` when setting up the link), and the
advertisements written (10/100 half and full, 1000 full, 2500 full
through MMD 7). While there is no link it logs STATUS, CTRL, PHPM and the
PHY's registers at 5, 10, 20, 40 seconds, then every 2 minutes (`logs |
grep igc`). **Tested in QEMU (igb) only:** the laptop's E3100 is the
first real one.


### rtl8125 (2026-11-26)

`/bin/rtl8125 BDF` (`c-progs/rtl8125.c`): Realtek's 2.5 GbE RTL8125 (A, B,
D; the Killer E3000 is `10ec:3000`) and 5 GbE RTL8126 (A), the wired card
of many AM5 and Intel desktop boards (the desktop PC's is an RTL8126,
`10ec:8126` rev 01). The registers in BAR 2 (BAR 0 is the same as I/O
ports). Whatever the firmware's network boot left running is stopped
(the receive gate closed, the FIFOs drained), then the chip's reset;
the PLL powered up; the MAC address from `MAC0`, else the chip's EEPROM
copy (`0x19E0`); interrupt moderation and RSS off; the MAC's OCP settings
of Linux's `rtl_hw_start_8125_common` (the classic 16-byte descriptor
format among them: `0xEB58` bit 0 cleared); the receive gate opened
(`MISC.RXDV_GATED_EN`). One receive and one transmit ring of 256
descriptors with 2 KiB buffers (the receive length counts the FCS, taken
off), broadcast and all multicast taken; transmits started through
`TxPoll` (0x90). The PHY through `GPHY_OCP` (the MII registers at
`0xA400 + 2 * register`): powered up, 10/100/1000 and 2.5 G (and 5 G on
the RTL8126, `0xA5D4`) advertised, auto-negotiation restarted. MSI on a
thread (polling every millisecond besides); the link and its speed (up to
5000 Mbit/s) from `PHYstatus` (0x6C). It prints the chip (its XID from
`TxConfig`: RTL8125A 609, B 641, D 688/689, RTL8126A 649/64A). Linux also
loads a PHY firmware patch (`rtl_nic/rtl8126a-*.fw`) when it has one and
works without it; this driver loads none. **QEMU emulates no card of this
family:** tested on the hardware only (`dmesg | grep rtl8125`).

**The watchdog** (2026-11-29). On the desktop PC's RTL8126 the network
stopped after a while (from minutes to at once): every unicast frame lost,
pings to the router too, while the link stayed up; restarting the driver
(`kill` of its process, which devmgr starts again) brought it back at once.
The watchdog's first log on the PC showed the cause: the card stopped
**sending**, the oldest frame given to it still its own after 3 s, its
transmitter idle (TxDescUnavail in IntrStatus 0x85). Realtek's chips can
miss a doorbell (`TxPoll`) when frames come close together; Linux's r8169
rings it again from its completion handler while frames wait ("TxPoll
requests are lost when the Tx packets are too close"). So does this driver
now, on its interrupt thread (every millisecond at least) while a frame
waits (2026-11-29, `_stepUI4d`). That did not help: the next log showed the
same (the frame the card's, IntrStatus 0x80, however often the doorbell
rang). What Linux's r8169 also does for this family, against the same
symptom ("transmit queue timed out"), is turn ASPM off in the device's own
PCIe link: Link Control (PCIe capability + 0x10) bits 0-1 (L0s, L1) and
bit 8 (clock power management), besides the chip's Config2/Config5 bits
this driver already cleared. It does now, at start (`ASPM off: link
control X -> Y` in `dmesg`), and the stuck line shows the link control
(2026-11-30, `_stepUI4e`). ASPM was already off (link control 0x0040)
and the card still stopped. So the driver's start was compared line by line
with r8169's for the RTL8126A (Linux's `RTL_GIGA_MAC_VER_70`, XID 0x64a)
and brought in line (`_stepUI4f`): `rtl_hw_init_8125` (out of the
firmware's out-of-band mode, the link list FIFO), Config3's Rdy_to_L23 off,
register 0xD8 bit 1 off, MAC OCP 0xE614 = 0x0400 in 0x0700 (this driver
had the RTL8127's 0x0F00), 0xE056 bits 4-7 clear, 0xEA1C bits 8-9 clear,
the extended tally counter, the receive pause slot, `rtl_enable_exit_l1`
(MAC OCP 0xC0AC 0x1F80: which events wake the chip from its L1 state, the
transmit doorbell among them) and **Energy-Efficient Ethernet's transmit
low-power idle off** (MAC OCP 0xE040 bits 0-1; Linux turns it on or off at
each link change, this driver did neither, so it ran as the firmware left
it) with its idle timer set as Linux sets it. The stuck line shows 0xE040
and 0xC0AC. The watchdog stays: a thread of its own
checks once a second that the interrupt thread runs (5 s),
that the oldest frame given to the card was sent (the same frame waiting 3 s, with a link), and
that something comes in (15 s with a link, while 5 or more frames were
sent: a LAN answers ARP at least); if not, it logs `the card is stuck (...)`
with the rings' positions and descriptors and the card's registers, and
ends; devmgr starts it again within a second. `dmesg | grep stuck` shows
each time.

## netd

`/bin/netd` (`rust/netd`, Rust, on [smoltcp](https://github.com/smoltcp-rs/smoltcp)
0.14, `/etc/svc/netd.svc`, target multi-user, `ready=/svc/net`):

- **Interfaces**: one smoltcp interface per card, named `eth0`, `eth1`,
  ... by the card's place among the network controllers in PCI order (it
  asks devmgr for the list; `lspci`), so the names do not depend on which
  driver started first. A card without a PCI slot gets the next name after
  those. `lo` is the loopback interface (a smoltcp interface whose frames
  go round again): 127.0.0.0/8, and a copy (/32) of every other
  interface's address, so traffic to this computer's own addresses stays
  inside, as on Linux.
- **Addresses and routes**: from `/etc/network.conf` when the card
  appears (below), changed with `ip`. Several addresses per interface (16
  at most), one default route.
- **IPv4, ARP, ICMP**: netd answers ARP and echo requests (pings) on every
  interface, and sends pings for `ping`.
- **IPv6** (step D4): each card gets its link-local address (fe80::/64
  from the MAC address, EUI-64) and, from routers' advertisements
  (smoltcp's SLAAC), global addresses and an IPv6 default route; lo has
  ::1. Neighbour discovery, ICMPv6 echo both ways (`ping -6`), TCP and UDP
  sockets. `/etc/network.conf`'s `NAME static6 ADDRESS/PREFIX [GATEWAY]`
  and `ip addr add fd00::1/64 dev eth0` add addresses by hand. No DHCPv6.
- **Several interfaces**: each has its own addresses and routes; a
  destination in an interface's subnet goes out there, others through the
  first interface with a default route (DHCP may give each one; `ip
  route` lists them all, the first one counts).
- **TCP and UDP sockets** for programs (below).
- One thread: it waits (`wait_many`) on the three listeners, the drivers'
  channels, the clients' and the sockets', until a frame, a request, a
  socket's bytes or smoltcp's next timer.

### /etc/network.conf

```
# NAME dhcp | NAME static ADDRESS/PREFIX [GATEWAY] | NAME off
# dns ADDRESS...   search DOMAIN...
eth0 dhcp
```

A card without a line gets DHCP; the image's file says `eth0 dhcp`.
`netcfg` changes it and applies it at once (step D6); after editing it by
hand, `sudo netcfg apply` (netd's `reconfigure` request: the card's
addresses, routes and DHCP are set again from the file, other cards and
open connections are left alone) or `sudo svc restart netd`.

### DHCP (step D3)

smoltcp's DHCPv4 client, one per interface configured `dhcp`: the
address, the default route (unless one is set already) and up to three
DNS servers, renewed and rebound as the lease runs out (and taken away if
it is lost). The requests carry the host name (`/etc/hostname`, option
12), so a router can list the computer by name. `ip addr` shows the
address as `dynamic` with its `valid_lft`, `ip route` the route as `proto
dhcp`; netd logs each lease (`logs -u netd`).

netd writes `/etc/resolv.conf` from the `dns` and `search` lines of
`network.conf` and DHCP's servers, with a first line `# Written by
netd`; a file without that line is the administrator's own and is left
alone (`man resolv.conf`). Since 2026-11-27 it is written aside and
renamed over the old one (a lookup never reads it half-written), netd
logs the servers each time ("DNS servers: ..."), and a renewal of the
same address whose answer has no DNS servers keeps the lease's (some
routers leave them out of the renewal; every lookup failed after it).

### DNS (step D3)

The resolver is the C library's (`libc/src/resolv.c`, `<resolv.h>`), as
on Unix: `getaddrinfo`, `getnameinfo` and `gethostbyname` look in
`/etc/hosts` first, then ask the servers of `/etc/resolv.conf` over UDP
(each in turn, `timeout`, `attempts`), and over TCP when the answer is
truncated; short names get the `search` domains (`ndots`). A and AAAA
records (IPv4 addresses first); CNAMEs followed by the server. `res_query`,
`res_search` and `dn_expand` are there for programs that read DNS
messages themselves, such as `host`. Rust's `std::net` and everything on
it resolve through `getaddrinfo`. The resolver's state is per thread
(2026-11-27): libcurl looks each name up on a thread of its own, several
at once, and a shared copy was rewritten under another lookup; the
sockets' per-thread receive buffer is freed when the thread ends.

**Many sockets** (2026-11-29). netd holds two handles for each socket (its
control channel and its data socket) and waits on both. Until then the
kernel allowed 1024 handles a process and 1024 items a wait, so past about
510 sockets (a browser on heavy sites, which can now open 1024 files)
netd's wait failed at once and it read no request, from any program: every
name lookup failed ("Couldn't resolve hostname", the update check's
"Temporary failure in name resolution"), or it could not make a handle for
memory and ended. The kernel now allows 16384 of each; netd takes at most
`MAX_SOCKS` (2048) sockets for all programs together and refuses more (the
program's `socket()` fails; logged once), and logs a failed wait. The
browser test holds 1000 sockets open (`sockhold`) and looks a name up and
fetches a page meanwhile. If lookups fail again: `ss | wc -l` and
`logs -u netd`.

### The control protocol: /svc/net

Text, one request per message, the answer one message whose last line is
`ok` or `error: ...` (`c-progs/netclient.h` is the client):

| Request | Answer lines | Who |
|---------|--------------|-----|
| `links` | `NAME DRIVER MAC up\|down\|no-carrier mtu N rx PACKETS tx PACKETS RXBYTES TXBYTES` (spaces in DRIVER as `_`) | anyone |
| `addrs` | `NAME ADDRESS/PREFIX` | anyone |
| `routes` | `default via GW dev NAME`, `NET/PREFIX dev NAME src ADDRESS` | anyone |
| `addr add\|del ADDRESS/PREFIX dev NAME` | — | root |
| `route add default via GW`, `route del default` | — | root |
| `link set NAME up\|down` | — | root |
| `ping ADDRESS SEQ TIMEOUT_MS SIZE` | `reply FROM SEQ BYTES MICROSECONDS` or `timeout` (no `ok`) | anyone |

netd reads who sent a request from the channel (the sender's credentials,
`rx_channel_read_creds`): changes need an effective uid of 0. Anyone may
ping, as Linux's unprivileged ICMP sockets allow.

## Sockets (step D2)

The C library's `socket`, `bind`, `listen`, `accept`/`accept4`,
`connect`, `send`/`recv`/`sendto`/`recvfrom`/`sendmsg`/`recvmsg` (no
ancillary data), `read`/`write`, `shutdown`, `getsockname`,
`getpeername`, `setsockopt`/`getsockopt`, `poll` and `select`,
non-blocking sockets (`SOCK_NONBLOCK`, `O_NONBLOCK`, `FIONBIO`,
`MSG_DONTWAIT`) and non-blocking `connect` (`EINPROGRESS`, then `poll`
for `POLLOUT` and `SO_ERROR`), `SO_RCVTIMEO`/`SO_SNDTIMEO`, `MSG_PEEK`,
`MSG_WAITALL`; `inet_pton`/`inet_ntop` (IPv4 and IPv6), `inet_aton`,
`htons` and friends; `getaddrinfo`, `getnameinfo`, `gethostbyname`,
`getservbyname` for numeric addresses, `localhost`, `/etc/hosts` and the
usual service names (names on the network need DNS, step D3).
`socketpair(AF_UNIX, SOCK_STREAM)` gives two connected pipe-like fds (a
kernel socket pair). Layouts and numbers are Linux's (musl's), so Rust's
`std::net` (`TcpStream`, `TcpListener`, `UdpSocket`, `connect_timeout`,
`to_socket_addrs`) works unchanged: `nettest` checks it. IPv6 too since
step D4: an `AF_INET6` socket is dual-stack, as Linux's by default (one
bound to `::` takes IPv4 connections too, their addresses shown as
`::ffff:a.b.c.d`); an `AF_INET` socket is IPv4 only. `IPV6_V6ONLY` is
accepted but has no effect yet.

**How a socket works.** `socket()` connects to `/svc/netsock`: that
channel is the socket's control channel to netd (`<rustux/netsock.h>`).
`bind`, `listen` and `connect` are requests on it. A TCP connection's
bytes travel on a kernel socket pair besides, the *data socket*: the
program's fd holds one end, netd the other, and copies between it and
smoltcp's TCP socket. The kernel buffers 64 KiB each way, which is the
flow control (a slow reader stops a fast sender at both ends), and
`read`, `write` and `poll` on the fd are the kernel's, as for a pipe. A
half-close is `RX_SOCKET_SHUTDOWN_WRITE` on the data socket (a kernel
addition of this step, `SYSCALL.md`): `shutdown(SHUT_WR)` makes netd send
a FIN, and the peer's FIN reaches the program as end-of-stream while it
can still write. A listening socket's new connections arrive as
`ACCEPTED` messages on its control channel, each with the new data
socket and control channel; `accept` takes one (so the backlog is
netd's: up to 8 handshakes at once per interface, plus the connections
waiting to be accepted). UDP datagrams are messages on the control
channel both ways (up to 65000 bytes). A reset reaches the program as
`ECONNRESET` on its next `read` or `write`.

**Ports.** `bind` to port 0 (or none) takes a free port from 49152 up;
ports below 1024 are root's (`EACCES`), checked by the credentials of
the message. `EADDRINUSE` when a port is taken; with `SO_REUSEADDR` only
listeners and bound sockets count. A socket bound to 0.0.0.0 is served
on every interface (lo too), one bound to an address on its interface
and lo.

| Socket option | |
|---------------|-|
| `SO_REUSEADDR`, `SO_KEEPALIVE` (75 s), `TCP_NODELAY` | passed to netd |
| `SO_RCVTIMEO`, `SO_SNDTIMEO` | in the library |
| `SO_ERROR`, `SO_TYPE`, `SO_ACCEPTCONN`, `SO_RCVBUF`/`SO_SNDBUF` (64 KiB) | read |
| `SO_BROADCAST`, `SO_LINGER`, `SO_REUSEPORT`, `IP_TTL`, ... | accepted, no effect |

**Unix-domain sockets with a path** (2026-12-09, `libc/src/unix.c`):
`socket(AF_UNIX, SOCK_STREAM)`, `bind` to an absolute path, `listen`,
`accept` (blocking, non-blocking with `EAGAIN`, and in `poll`/`select`),
`connect`, `getsockname`/`getpeername`, `shutdown`, `SO_PEERCRED` (the
other end's process, user and group, from the kernel's message
credentials, not from what the client says) and descriptors passed with
`SCM_RIGHTS`. The listener publishes its path as a service of the file
system (fsd's SERVE, like the system's own services): a `connect` reaches
it through fsd, which checks the folder's permissions; the two ends then
talk over a kernel socket pair, as `socketpair` does. The path is there
while the socket listens; `close` takes the service away (a later
`connect` gets `ECONNREFUSED`), `unlink` the name. `unixtest` checks it
(`runtests unix`).

Not yet: broadcast and multicast, raw sockets, Unix-domain datagram
sockets and abstract names (a path starting with a zero byte), passing
sockets to other programs (spawned programs get fds 0-2 only, as before).

## The firewall (step D5)

In netd (`rust/netd/src/fw.rs`): each frame a card gives netd, and each
one netd sends, is looked at before smoltcp and the wire (lo is never
filtered). Rules decide about **new conversations** only: a TCP
connection's first packet (SYN without ACK), a UDP datagram that is not
an answer, an ICMP or ICMPv6 echo request. The rest passes: TCP packets
with ACK (connections already made, and the answers to this computer's
own), UDP datagrams to a local port this computer sent from in the last
3 minutes (DNS and DHCP answers among them), ICMP answers and errors,
IPv6's neighbour discovery and router advertisements, ARP. So it is
stateful enough for a computer's own firewall, without a connection
table; a forged non-SYN TCP packet gets through to smoltcp, which drops
or resets it as for no connection.

```
allow|deny in|out tcp|udp|icmp|any [PORT[-PORT]] [from|to ADDRESS[/PREFIX]]
default in|out allow|deny
```

First match wins, then the direction's default. `/etc/firewall.conf` at
netd's start (`man firewall.conf`); `fwctl` shows and changes the
running rules (`fw ...` requests on `/svc/net`, root's) and `fwctl save`
writes them back. The image's rules deny new connections in but SSH's
and pings, and allow everything out:

```
enabled yes
default in deny
default out allow
allow in tcp 22
allow in icmp
```

`fwctl allow tcp 8080` puts a rule first (it wins over the others);
`fwctl` lists the rules with their hits and the packets dropped.

## SSH (step D5)

`sshd` (Rust, `rust/sshd`, the service `sshd`): the SSH protocol is the
[sunset](https://github.com/mkj/sunset) crate's (0BSD, by Dropbear's
author), vendored in `rust/vendor/sunset` with what a server needed: the
exit status, EOF and close of a session, the pty request's terminal and
size, window changes, and a window and packets larger than its embedded
defaults. curve25519-sha256 or mlkem768x25519 key exchange, an Ed25519
host key, chacha20-poly1305 or aes256-ctr; OpenSSH's clients connect.

- **When it runs** (2026-12-23): on by default on the Server edition,
  off on the Desktop (`enabled=server`, `SERVICES.md`; the edition from
  `/var/lib/rustica/edition`, on the live image its boot: multi-user or
  the desktop); `svc enable sshd` and `svc start sshd` turn it on, `svc
  disable sshd` off. Systems installed before 0.2.62 keep their
  `/etc/svc/sshd.svc` and `/etc/svc/enabled/sshd`, so sshd stays on
  there until `svc disable sshd`.
- **Not on aarch64 and riscv64 yet:** there `getrandom` mixes only the
  cycle counter and the clocks until the kernel reads the CPU's
  generator (`RNDR`, `Zkr`; `PORTING.md`), too weak for a host key, so
  sshd makes none: it logs "not started: on aarch64 this system's random
  numbers are not yet strong enough for SSH keys ..." and exits with 78,
  which its unit does not restart (`restart_prevent=78`; `svc status
  sshd`: failed, "it refused to run"). On an arm64 or riscv64 system
  installed before 0.2.62 the old unit has no `restart_prevent`: init
  starts it again until its start limit (5 in 30 s), then it is failed;
  `svc disable sshd` ends that.
- **Listening:** `[::]:22` (IPv4 too), `/etc/ssh/sshd_config` for the
  port, addresses and the rest (`man sshd_config`); it listens again when
  netd restarts.
- **The host key:** `/etc/ssh/ssh_host_ed25519_key` (Rustux's own form:
  the 32-byte seed in hexadecimal, mode 600) and `.pub` in OpenSSH's,
  made at the first start; its fingerprint is logged.
- **Logging in:** passwords through `sshd-session --check` (C, the same
  user database code as `login`: `/etc/shadow`); keys from
  `~/.ssh/authorized_keys` (Ed25519 only; options before the key type
  are not supported). root with a key only by default
  (`PermitRootLogin prohibit-password`); accounts with no password or a
  locked one cannot log in with a password. 6 failures close the
  connection.
- **Sessions:** `sshd-session USER [COMMAND]` runs the user's shell (or
  `shell -c COMMAND`) acting as the user (`rx_spawn_as`), in the home
  directory, with the login's environment, `TERM` when there is a
  terminal, `SSH_CONNECTION` and `SSH_CLIENT`; on a pseudo-terminal
  (step F7's) when the client asks for one, else on pipes (stdout and
  stderr apart). The exit status goes back to the client.
- **One thread per connection**, a loop over `poll()` on the socket and a
  pipe that the session's reader threads write to when the programs print.

Not yet: scp and sftp (subsystems), port and agent forwarding, RSA and
ECDSA user keys, environment from the client (`AcceptEnv`).

## The desktop (step D6)

- **The panel** shows `Net: eth0 10.0.2.15` (the first card that is up
  with an address), `connecting` (up, no address yet), `no cable`, `down`
  or `off` (netd not running), asked again every 3 seconds; a click opens
  Settings > Network.
- **Settings > Network**: the cards (state, address, gateway), the one
  selected with its driver, MAC address, traffic, DHCP lease and IPv6
  addresses; Automatic (DHCP), Fixed address (address/prefix and gateway,
  starting from what DHCP gave) or Off, then Apply; DNS servers of your
  own, tried before DHCP's. The changes are `netcfg` commands, as root
  (another user types their password: `sudo -S`).
- Programs that are not C tools ask netd with the C library's
  `rx_net_control(request, out, size)` (`<rustux/netsock.h>`; the
  toolkit's `rustica_ui::net` for Rust).

## Commands

- `ip` (`man ip`): `ip link`, `ip addr`, `ip route` in iproute2's form;
  `-s` counters, `-br` one line per interface; `addr add|del`, `route
  add|del default`, `link set up|down` as root.
- `ping` (`man ping`): `-c`, `-i`, `-W`, `-w`, `-s`, `-q`; the summary
  with packet loss and min/avg/max/mdev; exit status 0, 1 (no reply) or 2
  (an error such as no route).
- `nc` (`man nc`, OpenBSD netcat's form): `nc HOST PORT` connects, `nc
  -l PORT` listens (`-k` again and again); `-u` UDP, `-v`, `-z` (only
  connect), `-w`, `-s`, `-p`, `-N`. Standard input goes out, what comes
  in goes to standard output; at the end of the input nc half-closes.
- `ss` (`man ss`): netd's sockets, `-t`, `-u`, `-l`, `-a`, in iproute2's
  columns (`sockets` on `/svc/net`).
- `host` and `nslookup` (`man host`): A, AAAA, MX by default, `-t
  TYPE`, `-v`, a server to ask; addresses backwards (PTR).
- `curl` (`man curl`, Rust: ureq on rustls with ring, Mozilla's root
  certificates built in through webpki-roots): HTTP and HTTPS, `-o -O -L
  -I -i -f -s -S -v -k -H -d -X -A -u -m -w --cacert --connect-timeout`,
  gzip; FTP and FTPS (2026-12-10, AP3: suppaftp; passive mode, listing
  with `-l` or a URL ending in `/`, `-T` uploads, `--ssl-reqd` for
  explicit TLS, `ftps://` implicit); curl's exit statuses.
- `termscp` (`man termscp`): an FTP and FTPS client in the terminal. The clock must be right for certificates
  (the UEFI clock, `timedatectl`).
- `ping` takes names too, and IPv6 addresses (`-6`, `-4`; `ping6`).
- `ip -6 addr`, `ip -6 route`, `ip -6 route add default via ADDRESS`;
  `nc -6`, `host -t AAAA`.
- `netcfg` (`man netcfg`): `/etc/network.conf` changed and applied:
  `netcfg eth0 dhcp`, `netcfg eth0 static 192.168.1.20/24 192.168.1.1`,
  `netcfg eth0 off`, `netcfg dns 1.1.1.1`, `netcfg search lan`, `netcfg
  apply`; `netcfg` alone shows each card's configuration and state.
- `fwctl` (`man fwctl`): the firewall's rules.
- `sshd` (`man sshd`), `sshd-session` (sshd's helper).
- `nettest` (Rust, `rust/nettest`): `nettest local` checks `std::net`
  inside the computer; `connect`, `serve`, `udp` for tests across the
  network.

```
$ ip -br a
lo               UP             127.0.0.1/8
eth0             UP             10.0.2.15/24
$ ping -c 2 10.0.2.2
PING 10.0.2.2 (10.0.2.2) 56(84) bytes of data.
64 bytes from 10.0.2.2: icmp_seq=1 time=1.445 ms
64 bytes from 10.0.2.2: icmp_seq=2 time=0.957 ms

--- 10.0.2.2 ping statistics ---
2 packets transmitted, 2 received, 0% packet loss, time 1004ms
rtt min/avg/max/mdev = 0.957/1.201/1.445/0.244 ms
```

## In QEMU

```bash
qemu-system-x86_64 ... -netdev user,id=n0 -device virtio-net-pci,netdev=n0
```

QEMU's user-mode network has the gateway at 10.0.2.2 (it answers pings),
DNS at 10.0.2.3 and gives 10.0.2.15 by DHCP; for IPv6 it advertises
fec0::/64 from fe80::2 (fec0::2 answers pings). `-device e1000e` instead
of virtio-net-pci gives the Intel gigabit card, `-device igb` the 82576
that igc drives. Pings beyond
it reach the outside world only if the host lets QEMU use unprivileged
ICMP sockets (Linux's `net.ipv4.ping_group_range`). The host is 10.0.2.2 from the guest: a server listening
on the host's 127.0.0.1 is reached there (`nc 10.0.2.2 PORT`). The host
reaches the guest only through forwarded ports:

```bash
-netdev user,id=n0,hostfwd=tcp:127.0.0.1:2222-:22,hostfwd=tcp:127.0.0.1:8080-:8080
```

The network test reaches the guest at the frame level on a second card
too, a `-netdev dgram` "wire" to a peer written in Python
(`docs/TESTS.md`, network test).

Proxmox and KVM use the same virtio-net device (or an "Intel E1000E"
card). On the test laptop (2026-11-24) the wired card is a Killer E3100
(`8086:3100`, igc) and the Wi-Fi an Intel AX201-class `8086:06f0`, which
has no driver yet (Wi-Fi needs the card's firmware and WPA: a later
step).
