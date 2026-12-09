# FIG. 02: four agents on one job, one prompt to all of them.
#
#   cargo build --release && scripts/demo/setup.sh && vhs scripts/demo/swarm.tape
#
# Every agent here is scripts/demo/agent as a swarm member: it works until the
# take ends and answers whatever it is sent. Run from the repo root.

Output docs/assets/swarm.gif

Require flokr
Set Shell "zsh"
Set FontFamily "Fira Code"
Set FontSize 17
Set Width 1440
Set Height 1000
Set Margin 56
Set MarginFill "scripts/demo/frame-swarm.png"
Set Padding 24
Set BorderRadius 0
Set Framerate 30
Set TypingSpeed 60ms
Set Theme {"name":"flokr-stage","background":"#000000","foreground":"#ebe6db","cursor":"#ebe6db","selection":"#2a2a2a","black":"#161616","red":"#f28b9a","green":"#b9e3cc","yellow":"#efe3a8","blue":"#cfc0ef","magenta":"#f2b8d0","cyan":"#b9e0e6","white":"#d6d2c8","brightBlack":"#6a6762","brightRed":"#f5a7b3","brightGreen":"#ccebd9","brightYellow":"#f4ebc0","brightBlue":"#b7d3f2","brightMagenta":"#f6cde0","brightCyan":"#cde9ee","brightWhite":"#f4f0e8"}

# Open flokr off camera and start from its shell.
Hide
Type "source scripts/demo/env.sh && export FLOKR_DEMO_STORY=swarm && flokr"
Enter
Sleep 4.5s
Escape
Sleep 800ms
Show

Sleep 600ms
Type "flokr swarm spawn -n 4 --name port"
Sleep 300ms
Enter
Sleep 3.5s

# One prompt, every member: the card's wall lights as it lands on each.
Ctrl+B
Type "B"
Sleep 500ms
Type "run the tests and fix what breaks"
Sleep 300ms
Enter
Sleep 5s

Hide
Ctrl+B
Type "q"
Sleep 500ms
Type "tmux -L flokr kill-server"
Enter
Sleep 300ms
