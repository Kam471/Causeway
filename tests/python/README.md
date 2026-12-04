# Python tests

Tests for the Python helpers in `scripts/` and `tools/`. CI does not run them (it runs only cargo); run them by hand:

```
python3 -m unittest discover -s tests/python -v
```
