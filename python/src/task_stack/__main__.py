import os
import sys


def main() -> None:
    if sys.platform == "linux" and os.getenv("TASK_STACK_UI") != "tk":
        from .qt.application import run
    else:
        from .tk_main import main as run
    run()


if __name__ == "__main__":
    main()
