# Pollock subset

These files are a subset of the polluted files of the Pollock benchmark
(<https://github.com/HPI-Information-Systems/Pollock>, `polluted_files/`), by Gerardo Vitagliano and
the Information Systems Group of the Hasso Plattner Institute, under the MIT licence in `LICENSE`.

- `csv/`: every whole-file pollution, the unpolluted `source.csv`, and a few files of each row
  pollution, among them ones whose header row is polluted.
- `parameters/`: the dialect each file was written in, as the benchmark gives it.
- `clean/`: clean versions of some of the files, read as a control.

`crates/splitter-core/tests/benchmark.rs` scores them. To score the whole benchmark, point
`SPLITTER_POLLOCK` at a checkout's `polluted_files` folder.
