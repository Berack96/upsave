//! A small file made to expand must not take much more memory than `Limits::max_payload`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use upsave::{
    Error, Limits, LoadOptions, Migration, Migrations, Schema, decode_dynamic, read_meta_with,
};

/// The system allocator, counting the bytes in use and their peak.
struct Counting;

static USED: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let used = USED.fetch_add(layout.size(), Relaxed) + layout.size();
        PEAK.fetch_max(used, Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        USED.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const LIMIT: usize = 4 * 1024 * 1024;

/// A compressed JSON save with the digest of its content, whose data is `count` times `item`.
fn crafted(version: u8, item: &str, count: usize, schema: &Schema) -> Vec<u8> {
    let hash: String = schema.hash().iter().map(|b| format!("{b:02x}")).collect();
    let data = format!("[{}{item}]", format!("{item},").repeat(count - 1));
    let meta = r#"{"fields":{},"play_time_secs":0,"saved_at":0,"screenshot":null,"slot_name":""}"#;
    let text = |digest: &str| {
        format!(
            r#"{{"data":{data},"meta":{meta},"upsave":{{"container_version":{version},{digest}"format":1,"schema_hash":"{hash}","schema_version":1}}}}"#
        )
    };
    // Written as the canonical text already.
    let without = if version == 1 { "" } else { r#""digest":"","# };
    let digest = xxhash_rust::xxh3::xxh3_64(text(without).as_bytes());
    let mut lz4 = lz4_flex::frame::FrameEncoder::new(Vec::new());
    lz4.write_all(text(&format!(r#""digest":"{digest:016x}","#)).as_bytes())
        .unwrap();
    lz4.finish().unwrap()
}

#[test]
fn a_crafted_json_file_takes_a_few_times_the_limit() {
    let types = [
        ("0", r#"{"list":"u8"}"#),
        (r#"{"":0}"#, r#"{"list":{"map":["string","u8"]}}"#),
        ("[0]", r#"{"list":{"list":"u8"}}"#),
    ];
    for (version, (item, ty)) in [1, 2].into_iter().flat_map(|v| types.map(|t| (v, t))) {
        let schema = Schema::from_json(&format!(r#"{{"root":{ty},"types":{{}}}}"#)).unwrap();
        // Just under the limit, as text.
        let bytes = crafted(version, item, (LIMIT - 1000) / (item.len() + 1), &schema);
        assert!(bytes.len() < LIMIT / 100, "{item}: {} bytes", bytes.len());
        let chain = Migrations::new(vec![Migration {
            version: 1,
            name: "init".into(),
            schema,
            destructive: false,
            migrate: None,
        }])
        .unwrap();
        let limits = Limits { max_payload: LIMIT };
        let options = LoadOptions {
            limits,
            ..LoadOptions::default()
        };
        let peak_of = |run: &dyn Fn()| {
            let used = USED.load(Relaxed);
            PEAK.store(used, Relaxed);
            run();
            (PEAK.load(Relaxed) - used) as f64 / LIMIT as f64
        };
        let read = peak_of(&|| {
            read_meta_with(bytes.as_slice(), &limits).unwrap();
        });
        let load = peak_of(&|| {
            let result = decode_dynamic(&bytes, &chain, &options);
            assert!(
                matches!(result, Err(Error::PayloadTooLarge { .. })),
                "{item}"
            );
        });
        println!("version {version}, {item}: read_meta {read:.1}, load {load:.1} times the limit");
        assert!(
            read < 8.0 && load < 8.0,
            "version {version}, {item}: {read:.1} and {load:.1}"
        );
    }

    // In the same test: the allocator counts the memory of the whole process.
    #[cfg(feature = "ron")]
    {
        let text = format!(
            r#"(upsave:(container_version:1,format:2,schema_version:1,schema_hash:"",digest:"0"),data:[{}])"#,
            "[0],".repeat(25_000)
        );
        let used = USED.load(Relaxed);
        PEAK.store(used, Relaxed);
        let result = read_meta_with(text.as_bytes(), &Limits { max_payload: LIMIT });
        let peak = (PEAK.load(Relaxed) - used) as f64 / text.len() as f64;
        assert!(matches!(result, Err(Error::DigestMismatch)), "{result:?}");
        assert!(peak < 8.0, "RON: {peak:.1} times the text");
    }
}
