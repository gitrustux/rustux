// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

#ifndef _ARPA_NAMESER_H
#define _ARPA_NAMESER_H

#ifdef __cplusplus
#ifndef restrict
#define restrict __restrict
#endif
extern "C" {
#endif

#define NS_PACKETSZ 512
#define NS_MAXDNAME 1025
#define NS_HFIXEDSZ 12
#define NS_QFIXEDSZ 4
#define NS_RRFIXEDSZ 10
#define PACKETSZ NS_PACKETSZ
#define MAXDNAME NS_MAXDNAME
#define HFIXEDSZ NS_HFIXEDSZ
#define QFIXEDSZ NS_QFIXEDSZ
#define RRFIXEDSZ NS_RRFIXEDSZ

#define ns_c_in 1
#define C_IN 1
#define ns_t_a 1
#define ns_t_ns 2
#define ns_t_cname 5
#define ns_t_soa 6
#define ns_t_ptr 12
#define ns_t_mx 15
#define ns_t_txt 16
#define ns_t_aaaa 28
#define ns_t_srv 33
#define ns_t_any 255
#define T_A ns_t_a
#define T_NS ns_t_ns
#define T_CNAME ns_t_cname
#define T_SOA ns_t_soa
#define T_PTR ns_t_ptr
#define T_MX ns_t_mx
#define T_TXT ns_t_txt
#define T_AAAA ns_t_aaaa
#define T_SRV ns_t_srv
#define T_ANY ns_t_any

// Reading and writing a message's big-endian numbers (BIND's macros)
#define NS_GET16(s, cp) do { const unsigned char *t_cp = (const unsigned char *)(cp); \
    (s) = (unsigned short)((t_cp[0] << 8) | t_cp[1]); (cp) += 2; } while (0)
#define NS_GET32(l, cp) do { const unsigned char *t_cp = (const unsigned char *)(cp); \
    (l) = ((unsigned long)t_cp[0] << 24) | ((unsigned long)t_cp[1] << 16) | ((unsigned long)t_cp[2] << 8) | t_cp[3]; (cp) += 4; } while (0)
#define NS_PUT16(s, cp) do { unsigned t_s = (unsigned)(s); unsigned char *t_cp = (unsigned char *)(cp); \
    *t_cp++ = t_s >> 8; *t_cp = t_s; (cp) += 2; } while (0)
#define NS_PUT32(l, cp) do { unsigned long t_l = (unsigned long)(l); unsigned char *t_cp = (unsigned char *)(cp); \
    *t_cp++ = t_l >> 24; *t_cp++ = t_l >> 16; *t_cp++ = t_l >> 8; *t_cp = t_l; (cp) += 4; } while (0)
#define GETSHORT NS_GET16
#define GETLONG NS_GET32
#define PUTSHORT NS_PUT16
#define PUTLONG NS_PUT32

// A DNS message's header (BIND's, little-endian bit order)
typedef struct {
    unsigned id : 16;
    unsigned rd : 1, tc : 1, aa : 1, opcode : 4, qr : 1;
    unsigned rcode : 4, cd : 1, ad : 1, unused : 1, ra : 1;
    unsigned qdcount : 16, ancount : 16, nscount : 16, arcount : 16;
} HEADER;

#ifdef __cplusplus
}
#endif

#endif
