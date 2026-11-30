# Demo of fdate-singleday for the README.
# Render from the repository root:
#   nix shell nixpkgs#vhs -c vhs docs/singleday.tape
# The entries come from docs/singleday/<date>.txt via --query (run from that directory).

Output docs/singleday.gif

Require bash
Require cargo
Set Shell "bash"
Set FontSize 16
Set Width 1000
Set Height 560
Set Padding 20
Set Theme "TokyoNight"
Set TypingSpeed 35ms

Hide
Type "PS1='> '"
Enter
Type `cargo build --release --quiet --bin fdate-singleday && export PATH="$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')/release:$PATH" && cd docs/singleday && clear`
Enter
Wait+Line@5m /> *$/
# --debug shows the last key pressed below the summary
Type `fdate-singleday 2026-11-30 --block-len=30 --debug --query="sh -c 'cat {}.txt 2>/dev/null'"`
Enter
Sleep 1s
Show

Sleep 3s

# move the selection
Down@400ms 4
Sleep 1s

# next day: overlaps, open ended blocks, tag colors
Right
Sleep 3.5s

# type a time - and keep going into the date
Set TypingSpeed 250ms
Type "1430"
Sleep 1.5s
Type "99991231"
Sleep 3s

# ',' => back to the default date (keeping the time)
Type ","
Sleep 2s

# Enter prints date & time
Enter
Sleep 3s
