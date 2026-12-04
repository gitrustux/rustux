/*
 * The Rustica frontend is a library (rxns.h) for Rustica's browser, a Rust
 * program (userspace/rust/browser); this program only makes NetSurf's
 * Makefile link it, which shows nothing is missing.
 */
#include "rustica/rxns.h"

int main(int argc, char **argv)
{
	(void)argc;
	(void)argv;
	return rxns_init(800, 600, 1.0f) == 0 ? 0 : 1;
}
