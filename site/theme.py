"""Pick a color palette in a macOS or Linux terminal. Run with python3 theme.py."""

import sys
import termios
import tty

PALETTES = {
    "Solar Flare": ("f55328", "ff8945", "ffb158", "ffd28a", "fff0cc"),
    "Deep Sea": ("3984ed", "38ace4", "40cbd0", "77e1bc", "baf4c7"),
    "Ultraviolet": ("8a66ff", "b680ff", "d699fb", "f3b0e5", "ffd0df"),
}


def swatch(color):
    red, green, blue = bytes.fromhex(color)
    return f"\033[48;2;{red};{green};{blue}m    \033[0m"


def draw(selected):
    print("\033[H\033[2J\033[1mChoose a theme\033[0m\n")
    for index, (name, colors) in enumerate(PALETTES.items()):
        marker = "\033[38;2;255;111;59m>" if index == selected else " "
        print(f"{marker} {name:15}\033[0m" + "".join(map(swatch, colors)))
    print("\nUp / Down to move   Enter to select", flush=True)


def pick():
    original = termios.tcgetattr(sys.stdin)
    try:
        tty.setcbreak(sys.stdin)
        print("\033[?25l", end="")
        selected = 0
        while True:
            draw(selected)
            key = sys.stdin.read(1)
            if key == "\x1b":
                key = sys.stdin.read(1)
                if key in ("[", "O"):
                    key = "\x1b[" + sys.stdin.read(1)
            if key in ("\r", "\n"):
                return list(PALETTES)[selected]
            if key in ("", "q", "\x04"):
                return None
            if key in ("\x1b[B", "j"):
                selected = (selected + 1) % len(PALETTES)
            elif key in ("\x1b[A", "k"):
                selected = (selected - 1) % len(PALETTES)
    finally:
        termios.tcsetattr(sys.stdin, termios.TCSADRAIN, original)
        print("\033[?25h", end="")


if __name__ == "__main__":
    choice = pick()
    if choice:
        print(f"\033[1F\033[2KSelected: {choice}")
        print("  ".join(f"#{color}" for color in PALETTES[choice]))
