#![no_main]
//! Fuzz: leitor paginado `PagedZip` (busca de EOCD na cauda, ZIP64 e leitura LRU) nunca entra em pânico.
use libfuzzer_sys::fuzz_target;
use rd_apk::paged::PagedZip;
use std::sync::OnceLock;

fn scratch_path() -> &'static std::path::PathBuf {
    static PATH: OnceLock<std::path::PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        std::env::temp_dir().join(format!("rd-fuzz-paged-zip-{}.apk", std::process::id()))
    })
}

fuzz_target!(|data: &[u8]| {
    let path = scratch_path();
    if std::fs::write(path, data).is_err() {
        return;
    }
    if let Ok(pz) = PagedZip::open(path) {
        for entry in pz.entries().iter().take(4) {
            let _ = pz.read_entry(entry);
        }
    }
});
