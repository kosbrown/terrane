# Scale verification (Q2)

Scripts that build the plan's large sizes on the dev machine and check the results. The report
with every number is [`docs/verification.md`](../../docs/verification.md); the raw results are
the JSON files in [`results/`](results/).

| File | What it does |
|---|---|
| `graphs.py` | Writes the project files: `light` (N01 fixture: noise, masks, blur), `light_u16`, `erosion` (Hydraulic Erosion at S 1024, so refine levels run), `gpu` (noise, blur, thermal: the nodes with GPU kernels). Every Output writes RAW height. |
| `run.py` | Runs one `terrane build` under `/tmp/terrane-bigeval.lock`, samples RSS, folder size and load, stops a build above 12 GiB resident, can send SIGINT after half the tiles. |
| `checks.py` | Seam statistics with a control-line comparison and a self-test, tiled-against-direct windows, value and precision numbers, coarse-against-fine (refine levels), manifest summary. Streams 4-8 GiB files in bands; reads `r32` and `r16`. |
| `verify.py` | The campaign: `list`, `all`, one run by name, `summary`. |
| `test_checks.py` | Unit tests of the checks on synthetic files: `python3 -m unittest discover -s tools/scale -p 'test_*.py'`. |
| `results/` | One JSON file per run (the evidence of `docs/verification.md`). |

```sh
tools/agent-env.sh Q2 headless -- cargo build --release -j 2 -p terrane-cli --no-default-features --bin terrane
tools/agent-env.sh Q2 gpu -- cargo build --release -j 2 -p terrane-cli --bin terrane   # gpu-8k only
python3 tools/scale/verify.py list
python3 tools/scale/verify.py light-16k        # about 3 min on the dev machine
python3 tools/scale/verify.py all              # about 1 h; optional runs: erosion-32k, light-64k
```

Builds write to `target/q2-work/<run>/` and are deleted after their checks. Needs Python 3.10+
with numpy. Free disk: the largest run (light-64k, RAW u16) needs about 16 GB while it runs.
