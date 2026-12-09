# FIG. 01: two spaces, three agents, one needs you.
#
#   cargo build --release && scripts/demo/setup.sh && vhs scripts/demo/hero.tape
#
# The agents are scripts/demo/agent: they work, finish and stop on a prompt on
# a fixed schedule, so every take tells the same story. Run from the repo root.

Output docs/assets/hero.gif

Require flokr
Set Shell "zsh"
Set FontFamily "Fira Code"
Set FontSize 17
Set Width 1440
Set Height 1000
Set Margin 56
Set MarginFill "scripts/demo/frame-hero.png"
Set Padding 24
Set BorderRadius 0
Set Framerate 30
Set TypingSpeed 75ms
Set Theme {"name":"flokr-stage","background":"#000000","foreground":"#ebe6db","cursor":"#ebe6db","selection":"#2a2a2a","black":"#161616","red":"#f28b9a","green":"#b9e3cc","yellow":"#efe3a8","blue":"#cfc0ef","magenta":"#f2b8d0","cyan":"#b9e0e6","white":"#d6d2c8","brightBlack":"#6a6762","brightRed":"#f5a7b3","brightGreen":"#ccebd9","brightYellow":"#f4ebc0","brightBlue":"#b7d3f2","brightMagenta":"#f6cde0","brightCyan":"#cde9ee","brightWhite":"#f4f0e8"}

Hide
Type "source scripts/demo/env.sh && clear"
Enter
Sleep 500ms
Show

# Open flokr on a project: the greeting, its week and three recent projects.
Sleep 800ms
Type "flokr"
Sleep 300ms
Enter
Sleep 5s

# Any key but enter for the shell, then two agents in this space, named.
Escape
Sleep 1s
Ctrl+B
Type "a"
Sleep 400ms
Type "parser"
Enter
Sleep 1.5s
Ctrl+B
Type "a"
Sleep 400ms
Type "login"
Enter
Sleep 2s

# Over to another project; a third agent there.
Ctrl+B
Type "s"
Sleep 1.2s
Type "web"
Sleep 600ms
Enter
Sleep 1.5s
Ctrl+B
Type "a"
Sleep 400ms
Type "landing"
Enter

# Meanwhile, back in api: one finishes, one stops to ask. The sidebar says so.
Sleep 4.5s

# The sidebar's c goes to the next agent waiting on you.
Ctrl+B
Type " "
Sleep 1s
Type "c"
Sleep 2.5s
Ctrl+B
Type "j"
Sleep 1s
Type "1"
Enter
Sleep 4.5s

Hide
Ctrl+B
Type "q"
Sleep 500ms
Type "tmux -L flokr kill-server"
Enter
Sleep 300ms
