//! The registry as the app uses it: the public API alone, real engines, and files in a folder that goes away.

// Without `cfg(test)` Clippy takes the helpers for ordinary code, where `unwrap` is not allowed.
#[cfg(test)]
mod cards;
#[cfg(test)]
mod data;
#[cfg(test)]
mod example;
#[cfg(test)]
mod looks;
#[cfg(test)]
mod reach;
#[cfg(test)]
mod sections;
#[cfg(test)]
mod support;
#[cfg(test)]
mod versions;
