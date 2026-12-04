# Changelog

## 2.0.1, patched for Jatayu

Vendored from crates.io's `sherpa-onnx` 2.0.1 (see the workspace
`Cargo.toml`, `[patch.crates-io]`) for one thing the published wrapper drops:
how sure the recogniser was of what it heard. The native library is not
touched -- `sherpa-onnx-sys` 2.0.1 still comes from crates.io and still
downloads the same prebuilt library -- and nothing else changed in substance.

- `OfflineRecognizerResult::ys_log_probs: Option<Vec<f32>>`: the per-token
  log-probabilities the native library already writes into the JSON a result
  is read from (for a transducer such as NeMo's Parakeet), aligned one to one
  with `tokens`. `#[serde(default)]`: a result without the key is `None`.
  Jatayu turns them into the recogniser's confidence in a spoken turn.
- `OfflineRecognizerResult::from_json`, which `OfflineStream::get_result` now
  reads with: C++ streams print a float that is not finite as `nan`, `-nan`,
  `inf` or `-inf`, which is not JSON, and one such log-probability made the
  whole result unreadable -- every word lost, not just the figure. When the
  JSON does not parse as written, those words are quoted and it is read again;
  `ys_log_probs`, `timestamps` and `durations` read a quoted word as the float
  it names.

The sources were also run through the workspace's `rustfmt.toml`, so
`cargo fmt --all -- --check` passes over them; compare with upstream ignoring
layout. Goes when upstream's Rust wrapper reads `ys_log_probs` itself (the
change is small enough to offer to k2-fsa/sherpa-onnx).
