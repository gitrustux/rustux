# Demand paging (DESKTOP.md step F1): vmtest (the lines with numbers that
# vary are left out)
vmtest | grep -v "^       "
# The firmware's boot services memory (2026-12-21, BOOT.md): given to the
# page allocator before init started
dmesg | grep -c 'boot services memory: [0-9]* KiB given to the page allocator'
