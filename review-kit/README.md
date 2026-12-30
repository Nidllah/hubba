# Review kit

Temporary, not part of hubba. For trying hubba in a throwaway Linux container with invented
data: `./review-kit/review.sh setup`, then `./review-kit/review.sh help`.

- `demo.py` writes the invented boards, `pair.py` pairs the two pretend computers.
- Everything it makes is in `/tmp/hubba-review` (change it with `KIT=`).
- Several demos at once: each its own `KIT=` and `SCREEN=`.
