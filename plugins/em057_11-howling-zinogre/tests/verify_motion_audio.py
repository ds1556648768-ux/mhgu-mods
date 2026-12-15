"""Replay Howling Zinogre's motion sounds through the Frontier dispatcher."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "tools/mhfz-monster-port/tests"))
from motion_audio import main, verify

if __name__ == "__main__":
    main()
