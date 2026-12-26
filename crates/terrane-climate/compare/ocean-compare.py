#!/usr/bin/env python3
"""Compares the ocean port (package N21c) with the JavaScript model, cell by cell.

Inputs: the output of ocean-js.mjs and of the example ocean_compare (same cases).
For each field: the largest absolute difference over the sea cells, the largest value of the
field (for scale) and the correlation. Writes the compact fixture for tests/ocean_js.rs when
a third argument is given.

Usage: python3 ocean-compare.py <js.json> <rust.json> [fixture.json]
"""
import json
import math
import sys

BLOCK = 10
N = 200


def corr(a, b):
    n = len(a)
    if n < 2:
        return 1.0
    ma, mb = sum(a) / n, sum(b) / n
    sa = sum((x - ma) ** 2 for x in a)
    sb = sum((y - mb) ** 2 for y in b)
    if sa == 0 or sb == 0:
        return 1.0 if sa == sb else 0.0
    return sum((x - ma) * (y - mb) for x, y in zip(a, b)) / math.sqrt(sa * sb)


def field_row(name, js, rs, cells):
    a = [js[i] for i in cells]
    b = [rs[i] for i in cells]
    diff = max((abs(x - y) for x, y in zip(a, b)), default=0.0)
    scale = max((abs(x) for x in a), default=0.0)
    return name, diff, scale, corr(a, b)


def blocks(field, cells_mask):
    out = []
    for by in range(0, N, BLOCK):
        for bx in range(0, N, BLOCK):
            s = c = 0
            for y in range(by, by + BLOCK):
                for x in range(bx, bx + BLOCK):
                    i = y * N + x
                    if cells_mask[i]:
                        s += field[i]
                        c += 1
            out.append(round(s / c, 6) if c else None)
    return out


def main():
    js_all = json.load(open(sys.argv[1]))
    rs_all = json.load(open(sys.argv[2]))
    fixture = {}
    worst = {}
    for name, rs in rs_all.items():
        js = js_all[name]
        grid = js['grid']
        ocean = [grid[i * 4 + 1] <= 120 for i in range(N * N)]
        lake = [grid[i * 4 + 1] == 128 for i in range(N * N)]
        sea = [i for i in range(N * N) if ocean[i]]
        wet = [i for i in range(N * N) if ocean[i] or lake[i]]
        rows = []
        for k in ['TRNG', 'TFORM', 'TUMX', 'MIXF', 'DU', 'DV']:
            rows.append(field_row('static ' + k, js['statics'][k], rs['statics'][k], sea))
        for k in range(12):
            rows.append(field_row(f'static A[{k}]', js['statics']['A'][k], rs['statics']['A'][k], sea))
        for k in ['SST', 'UO', 'VO', 'UOS', 'VOS', 'LSU', 'LSV', 'UT', 'VT', 'SG', 'surge']:
            rows.append(field_row('end ' + k, js['state'][k], rs['state'][k], sea))
        rows.append(field_row('end ETA', js['state']['ETA'], rs['state']['ETA'], wet))
        sums = js['sums']
        for s, r in enumerate(rs['seasons']):
            n = sums['n'][s]
            for key, jk in [('sst_map', 'sst'), ('drift_u', 'u'), ('drift_v', 'v')]:
                jsf = [v / n for v in sums[jk][s]]
                cells = wet if key == 'sst_map' else sea
                rows.append(field_row(f'season {s} {key}', jsf, r[key], cells))
        table = []
        for jsr in js['res']:
            s = jsr['s']
            r = rs['seasons'][s]
            for k in ['tL', 'tS', 'sst', 'cloud', 'rain', 'wind', 'pmean', 'surge', 'deep']:
                want = jsr[k]
                if k == 'deep' and want < -1e8:
                    want = 0.0
                got = r[k]
                table.append((f'season {s} {k}', want, got))
        print(f'== {name}: Rust year {rs["seconds"]:.1f} s, JS year {js["ms"] / 1000:.1f} s')
        print(f'   tide run JS {js["statics"]["info"]} Rust {rs["statics"]["info"]}')
        jl, rl = js['statics']['lakes'], rs['statics']['lakes']
        lake_diff = 0.0
        for a, b in zip(jl, rl):
            for k in ['n', 'cx', 'cy', 'L', 'h', 'T', 'tide']:
                lake_diff = max(lake_diff, abs(a[k] - b[k]) / max(1e-9, abs(a[k])))
        print(f'   lakes JS {len(jl)} Rust {len(rl)}, largest relative difference {lake_diff:.2e}')
        for row in rows:
            flag = '' if row[1] <= 1e-3 * max(1.0, row[2]) else '   <--'
            print(f'   {row[0]:26} diff {row[1]:.3e}  max {row[2]:.3e}  corr {row[3]:.6f}{flag}')
        for label, want, got in table:
            flag = '' if abs(want - got) <= 0.01 else '   <--'
            print(f'   {label:26} JS {want:12.6f} Rust {got:12.6f} diff {got - want:+.2e}{flag}')
        worst[name] = (max(r[1] / max(1.0, r[2]) for r in rows), max(abs(w - g) for _, w, g in table))
        # compact fixture: tables, block means of the main fields, scalar facts
        fx = {'geo': js['geo'], 'seed': js['seed'], 'grid': f'{name.replace("-ocean", "")}.png',
              'lakes': len(jl), 'tide_steps': js['statics']['info']['steps'], 'table': {}}
        for label, want, _ in table:
            fx['table'][label] = want
        fx['blocks'] = {
            'range': blocks(js['statics']['TRNG'], ocean),
            'mixing': blocks(js['statics']['MIXF'], ocean),
            'max_current': blocks(js['statics']['TUMX'], ocean),
            'deep_speed': blocks([math.hypot(u, v) for u, v in zip(js['statics']['DU'], js['statics']['DV'])], ocean),
        }
        for s in range(4):
            n = sums['n'][s]
            fx['blocks'][f'sst_{s}'] = blocks([v / n for v in sums['sst'][s]], [o or l for o, l in zip(ocean, lake)])
            fx['blocks'][f'drift_u_{s}'] = blocks([v / n for v in sums['u'][s]], ocean)
            fx['blocks'][f'drift_v_{s}'] = blocks([v / n for v in sums['v'][s]], ocean)
        fixture[name] = fx
    print('worst (field diff / max(1, scale), table diff):', worst)
    if len(sys.argv) > 3:
        json.dump(fixture, open(sys.argv[3], 'w'), indent=None, separators=(',', ':'))


if __name__ == '__main__':
    main()
