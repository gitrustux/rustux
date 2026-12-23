#!/bin/bash
# LB13's test with Intel's VT-d (QEMU's intel-iommu) in place of AMD-Vi
# (AI7b, 2026-12-23; docs/LAB.md "AI7b", docs/TESTS.md).
#
#   scripts/run-lb13-vtd-test.sh [KERNEL.efi]
IOMMU=intel exec "$(dirname "$0")/run-lb13-test.sh" "$@"
