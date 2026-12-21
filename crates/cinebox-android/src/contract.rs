//! The JNI contract with the Java side: the codes of the enums that cross it,
//! the Java methods this side calls, and the text formats of the values passed.
//!
//! android/jni-contract.json lists all of it. The tests here check this side
//! against that file, and the Java unit tests check the Java side against it,
//! so a change to one side that the other does not follow fails a test.

pub(crate) mod codes;
pub(crate) mod formats;
pub(crate) mod methods;
#[cfg(test)]
mod tests;
