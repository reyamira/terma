# Run from the checkout with: terma play examples/theme.tape
Session terma-theme-demo
Viewport 48 11
Cwd ".."
Launch "python3" "site/theme.py"

Wait "Choose a theme"
Key down
Wait "> Deep Sea"
Key enter
Wait "Selected: Deep Sea"
Wait "#3984ed"
Stop
