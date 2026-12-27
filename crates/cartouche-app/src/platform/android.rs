//! Android loads the library and calls it: there is no `main`.

rune::android_main!(crate::run);
