# Nostyra

## Branching
- All work happens on `dev`. Never commit directly to `main`.
- `main` only moves at release time: merge `dev` into `main`, then build the release from that `main` commit (and tag it there).
- After a release, continue on `dev` (fast-forward `dev` to `main` if the merge created a merge commit).
