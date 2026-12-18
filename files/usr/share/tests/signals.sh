# Faults as signals (W6, docs/SYSCALL.md "Exceptions") and signals sent
# (SV2b, docs/USERSPACE.md "Signals"): sigtest's checks
# (checks tagged with an architecture, run there only, are left out when
# they pass, so that the output is the same everywhere)
sigtest | grep -v '^  ok   \[x86-64\] '
