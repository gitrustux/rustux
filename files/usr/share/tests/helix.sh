# Helix (0.2.63, T2; man hx): hx starts, its grammars are built in, and
# the Rust grammar's parser and queries are found in /usr/share/helix
# (the editing itself: scripts/run-helix-test.sh)
hx --version
hx --grammar fetch
hx --health rust 2>&1 | grep -E '^(Tree-sitter parser|Highlight queries|Textobject queries|Indent queries)' | grep -c '✓'
hx --health python 2>&1 | grep -E '^(Tree-sitter parser|Highlight queries)' | grep -c '✓'
hx --health clipboard
