"""Execute trusted React Native source locally, using Surface for layout and pixels."""
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import tempfile

from .pixels import draw, png
from .simulator import Simulator


def binary():
    """The Rust `surface` program, which lays out and paints screens as `surface serve` does."""
    path = Path(os.getenv('SURFACE_BIN') or Path.home()/'.local/bin/surface')
    return path if path.is_file() and os.access(path,os.X_OK) else None


def paint(spec, device, out):
    """Draw the screen with the Rust renderer: real typefaces, anti-aliasing and rounded corners.
    Returns False when that program is missing or predates `render`, so the caller can say so."""
    program = binary()
    if program is None:
        return False
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder)/'app.json'
        path.write_text(json.dumps(spec))
        result = subprocess.run([str(program),'render','--spec',str(path),'--device',device,'--png',str(out)],
                                capture_output=True,text=True,timeout=30)
    if result.returncode==2 and 'usage:' in result.stderr:
        return False  # An older build without the render command.
    if result.returncode:
        raise ValueError('Surface renderer failed: '+(result.stderr.strip() or 'no output'))
    return True


def run(args):
    host = Path(__file__).resolve().parents[1]/'rn-host'
    if not (host/'node_modules/react').is_dir():
        raise ValueError('Install the locked React Native host dependencies with npm ci --prefix rn-host')
    if args.path.suffix.lower() not in ('.js','.jsx','.mjs') or not args.path.is_file():
        raise ValueError('Expected a registered JavaScript or JSX component')
    command = ['node',str(host/'src/drive.mjs'),str(args.path.resolve()),*args.event]
    try:
        process = subprocess.run(command,env=dict(os.environ,SURFACE_RN_OS=args.platform),
                                 capture_output=True,text=True,timeout=45)
    except subprocess.TimeoutExpired:
        raise ValueError('React Native host timed out') from None
    if process.returncode:
        raise ValueError(process.stderr.strip() or 'React Native host failed')
    previous = Counter()
    frames = []
    for step in json.loads(process.stdout):
        sim = Simulator(dict(spec=step['app'],device=args.device))
        labels = [node['label'] for node in sim.nodes if node.get('label')]
        current = Counter(labels)
        frame = {k:step[k] for k in ('event','interactive','missing','droppedStyles','errors','note')}
        frame.update(labels=labels,added=list((current-previous).elements()),removed=list((previous-current).elements()))
        frames.append(frame)
        previous = current
    renderer = None
    if args.png:
        renderer = 'surface'
        if not paint(step['app'],args.device,args.png):
            # A block-letter preview: the layout is right, the letters and corners are not.
            renderer = 'preview'
            args.png.write_bytes(png(sim.width,sim.height,draw(sim.width,sim.height,sim.nodes)))
    if args.spec_out:
        args.spec_out.write_text(json.dumps(step['app'],indent=2)+'\n')
    ok = not any(f['errors'] for f in frames)
    print(json.dumps(dict(sim.observe(),ok=ok,engine='React Native',platform=args.platform,frames=frames,renderer=renderer)))
    return int(not ok)
