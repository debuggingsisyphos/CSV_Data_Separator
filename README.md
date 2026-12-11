# splitter

Split a messy CSV text column into clean columns.

Data providers often cram several pieces of information into one free-text column, for example
product names like `Intel Core i7-12700K, 12C/20T, 3,60GHz, boxed`. `splitter` analyses the whole
column, proposes new columns one at a time ("a number followed by GHz"), and lets you accept or
decline each proposal. Accepted proposals are saved as a human-readable recipe that can be re-applied
to the next delivery without any interaction. The original column is always kept, and whatever text
no rule covers ends up in a residual column.

The tool is domain-agnostic: it has no built-in knowledge about products or any other domain.

## Status

Work in progress. See [docs/DESIGN.md](docs/DESIGN.md) for the design.

## License

MIT
