#!/usr/bin/env python3
"""Writes the N21a comparison fixtures from the output of run-js.mjs.

For each case: tests/data/<case>.png (the Tempestarium world grid, 200 x 200 RGB, exactly the
grid that the JavaScript model ran on) and one entry in tests/data/js-reference.json: the map
geometry, the seed, the four-season table of Tempestarium (SEAS.res) and the season
precipitation on land as 20 x 20 block means (mm, scaled to a full season).

Usage: python3 make-fixtures.py <js-results.json> <tests/data dir>
"""
import json
import struct
import sys
import zlib

RAIN_SCALE = 8760 / (1825 * 1800 / 3600)
KEYS = ['tL', 'tS', 'tmin', 'tmax', 'frost', 'sst', 'wind', 'wmax', 'gale', 'cloud', 'rh', 'wet',
        'wetL', 'snowFrac', 'rain', 'p10', 'rmax', 'snowL', 'smax', 'ice', 'pmean', 'pmin',
        'pmax', 'storms', 'fog']
BLOCK = 10


def png_rgb(path, n, rgb):
    raw = b''.join(b'\x00' + bytes(rgb[y * n * 3:(y + 1) * n * 3]) for y in range(n))

    def chunk(kind, data):
        c = struct.pack('>I', len(data)) + kind + data
        return c + struct.pack('>I', zlib.crc32(kind + data) & 0xffffffff)

    head = struct.pack('>IIBBBBB', n, n, 8, 2, 0, 0, 0)
    with open(path, 'wb') as f:
        f.write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', head) + chunk(b'IDAT', zlib.compress(raw, 9))
                + chunk(b'IEND', b''))


def blocks(acc, grid, n):
    out = []
    for by in range(0, n, BLOCK):
        for bx in range(0, n, BLOCK):
            s = c = 0
            for y in range(by, by + BLOCK):
                for x in range(bx, bx + BLOCK):
                    i = y * n + x
                    if grid[i * 4 + 1] == 255:
                        s += acc[i] * RAIN_SCALE
                        c += 1
            out.append(round(s / c, 3) if c else None)
    return out


def main():
    src, out_dir = sys.argv[1], sys.argv[2]
    data = json.load(open(src))
    ref = {}
    for name, case in data.items():
        n = 200
        grid = case['grid']
        rgb = [grid[i * 4 + k] for i in range(n * n) for k in range(3)]
        png_rgb(f'{out_dir}/{name}.png', n, rgb)
        seasons = []
        for r in case['res']:
            s = {k: r[k] for k in KEYS}
            s['s'] = r['s']
            s['rain_blocks'] = blocks(case['acc'][r['s']], grid, n)
            seasons.append(s)
        ref[name] = {'geo': case['geo'], 'seed': case['seed'], 'ocean': case['ocean'],
                     'js_ms': round(case['ms']), 'seasons': seasons}
    json.dump(ref, open(f'{out_dir}/js-reference.json', 'w'), indent=1)


if __name__ == '__main__':
    main()
