//! `icu_segmenter_data` 2.4.0 with the Burmese, Chinese, Japanese, Khmer, Lao and Thai dictionaries emptied. They only
//! find word ends inside such text, and were 3 MB of the app. Everything else is unchanged, so other line breaks are too.

#![no_std]

include!("../data/mod.rs");

/// For the docs of `icu_segmenter`.
#[macro_export]
macro_rules! unicode_tag {
    () => {
        "18.0.0"
    };
}
