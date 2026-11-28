#![no_main]
//! Fuzz: parser XAPK (`Xapk::from_zip` sobre ZIP/manifest.json/splits não confiáveis) nunca entra em pânico.
use libfuzzer_sys::fuzz_target;
use rd_apk::xapk::Xapk;
use rd_apk::zip::Zip;

fuzz_target!(|data: &[u8]| {
    let Ok(zip) = Zip::parse(data.to_vec()) else {
        return;
    };
    if let Ok(bundle) = Xapk::from_zip(&zip) {
        let _ = bundle.split_summaries();
    }
});
