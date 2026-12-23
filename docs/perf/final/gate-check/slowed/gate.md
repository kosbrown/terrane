# Regression gate (FAILED)

A kernel fails when the median over its thread counts of `current ns/px / baseline ns/px` is above 1.25 (a slow-down of more than 25 %). Measured on the machine of the current report.

| Kernel | Slow-down (median) | Ratios per thread count | Result |
|---|---:|---|---|
| blur_gaussian_sigma16 | 1.79x | 1T 3.39, 2T 1.79, 4T 0.89 | regression |
