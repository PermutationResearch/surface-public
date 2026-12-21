"""Run a tenant's offline Surface scenarios on macOS."""
import argparse
from pathlib import Path
import sys

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from surface_app.fleet import ROOT, run


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('tenant')
    parser.add_argument('--root',type=Path,default=ROOT/'var/fleet')
    parser.add_argument('--jobs',type=int,default=2)
    parser.add_argument('--timeout',type=int,default=18)
    parser.add_argument('--retries',type=int,default=1)
    args = parser.parse_args()
    try:
        path,report = run(**vars(args))
    except (ValueError,OSError) as exc:
        parser.error(str(exc))
    print(f"{report['passed']}/{len(report['results'])} passed. Report at {path}")
    return int(report['passed']!=len(report['results']))


if __name__=='__main__':
    sys.exit(main())
