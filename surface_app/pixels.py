"""Portable RGBA canvas, 8-bit PNG codec and pixel comparisons."""
import struct
import zlib

from .transports import PNG, geometry

# Five rows of three-bit masks, used for compact offscreen previews.
ALPHABET = dict(zip('ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 -:./!?',
    '25755 65656 34443 65556 74647 74644 34553 55755 72227 11152 55655 44447 57755 '
    '57775 25552 65644 25573 65655 34216 72222 55557 55552 55775 55255 55222 71247 '
    '75557 26227 71247 71217 55711 74617 34757 71222 75757 75716 00000 00700 02020 '
    '00002 11244 22202 71202'.split()))


def chunk(name, data):
    return struct.pack('!I', len(data)) + name + data + struct.pack('!I', zlib.crc32(name + data))


def png(w, h, pixels):
    stride = 4 * w
    image = b''.join(b'\0' + pixels[i:i+stride] for i in range(0, len(pixels), stride))
    return PNG + chunk(b'IHDR', struct.pack('!IIBBBBB', w, h, 8, 6, 0, 0, 0)) + \
        chunk(b'IDAT', zlib.compress(image, 3)) + chunk(b'IEND', b'')


def decode(raw):
    w, h = geometry(raw)
    if not 0 < w <= 4096 or not 0 < h <= 4096 or w*h > 8388608 or raw[24:29] != bytes([8, 6, 0, 0, 0]):
        raise ValueError('Expected noninterlaced RGBA')
    compressed = bytearray()
    pos = 8
    while pos < len(raw):
        if pos+12 > len(raw):
            raise ValueError('Truncated PNG')
        size, name = struct.unpack_from('!I4s', raw, pos)
        end = pos + 8 + size
        if end + 4 > len(raw) or zlib.crc32(raw[pos+4:end]) != int.from_bytes(raw[end:end+4], 'big'):
            raise ValueError('Invalid PNG checksum')
        if name == b'IDAT':
            compressed.extend(raw[pos+8:end])
        pos = end + 4
        if name == b'IEND':
            break
    if name != b'IEND':
        raise ValueError('Missing end of image')
    stride = 4*w
    expected = h * (stride + 1)
    stream = zlib.decompressobj()
    data = stream.decompress(compressed, expected + 1)
    if not stream.eof or len(data) != expected:
        raise ValueError('Invalid scanline length')
    out = bytearray()
    prev = bytes(stride)
    for i in range(0, expected, stride + 1):
        filt = data[i]
        row = bytearray(data[i+1:i+1+stride])
        if filt > 4:
            raise ValueError('Unknown PNG filter')
        if filt:
            for j in range(stride):
                a = row[j-4] if j >= 4 else 0
                b = prev[j]
                c = prev[j-4] if j >= 4 else 0
                if filt == 4:
                    p = a + b - c
                    delta = min((a, b, c), key=lambda k: abs(p-k))
                else:
                    delta = (0, a, b, (a+b)//2)[filt]
                row[j] = (row[j] + delta) & 255
        out.extend(row)
        prev = row
    return out


def rgb(value):
    if not isinstance(value, str) or not value.startswith('#'):
        return b'\x20\x29\x39\xff'
    hexcode = value[1:]
    if len(hexcode) == 3:
        hexcode = ''.join(c*2 for c in hexcode)
    color = bytes.fromhex(hexcode)
    if len(color) not in (3, 4):
        raise ValueError('Invalid color')
    return (color + b'\xff')[:4]


def draw(width, height, items):
    image = bytearray(b'\xff' * (width*height*4))

    def fill(x, y, w, h, color):
        left, right = max(0, x), min(width, x+w)
        if left >= right:
            return
        run = color * (right-left)
        for line in range(max(0, y), min(height, y+h)):
            start = 4*(width*line + left)
            image[start:start+len(run)] = run

    for node in items:
        if not node['visible']:
            continue
        rect = node['frame']
        x, y, w, h = (rect[k] for k in ('x', 'y', 'w', 'h'))
        if node['background'] and node.get('polygon'):
            points = node['polygon']
            color = rgb(node['background'])
            for row in range(max(0,y),min(height,y+h)):
                intersections = [round(a+(row-b)*(c-a)/(d-b))
                                 for (a,b),(c,d) in zip(points,points[1:]+points[:1])
                                 if min(b,d)<=row<max(b,d)]
                if intersections:
                    fill(min(intersections),row,max(intersections)-min(intersections),1,color)
        elif node['background']:
            fill(x, y, w, h, rgb(node['background']))
        if node['stroke'] and not node.get('polygon'):
            stroke = min(node['stroke'], w//2, h//2)
            border = rgb(node['border'])
            for side in (x, x+w-stroke):
                fill(side, y, stroke, h, border)
            for side in (y, y+h-stroke):
                fill(x, side, w, stroke, border)
        scale = min(6, max(1, int(node['size'])//7))
        color = rgb(node['color'])
        for idx, ch in enumerate(node['label'][:max(0, w//(4*scale)-1)].upper()):
            for row, bits in enumerate(ALPHABET.get(ch, ALPHABET['?'])):
                for col in range(3):
                    if int(bits) & (4 >> col):
                        fill(x+6+(idx*4+col)*scale, y+(h-5*scale)//2+row*scale, scale, scale, color)
    return image


def diff(raw, w, h, pixels, tolerance):
    if geometry(raw) != (w, h) or not 0 <= tolerance <= 255:
        raise ValueError('Invalid comparison')
    oracle = decode(raw)
    if pixels == oracle:
        return dict(ok=True, different=0, pixels=w*h)
    changed = sum(any(abs(pixels[j]-oracle[j]) > tolerance for j in range(i, i+4))
                  for i in range(0, len(pixels), 4))
    return dict(ok=not changed, different=changed, pixels=w*h)
