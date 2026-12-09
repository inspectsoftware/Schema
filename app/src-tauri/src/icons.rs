use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use tauri::http::{Request, Response, Uri, header};
use tauri::{Builder, Runtime, UriSchemeResponder};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP,
    ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT};
use windows::core::HSTRING;

const WORKERS: usize = 3;
const MAX_FILE_BYTES: usize = 8 << 20;
const PER_FILE: &[&str] =
    &["exe", "lnk", "url", "ico", "cur", "ani", "appref-ms", "msc", "scr", "cpl", "website", "library-ms"];
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Key {
    Ext(String),
    File(String),
}

struct Job {
    key: Key,
    path: String,
    px: u32,
    responder: UriSchemeResponder,
}

#[derive(Default)]
struct Cache {
    icons: HashMap<(Key, u32), Vec<u8>>,
    file_bytes: usize,
}

type SharedCache = Arc<Mutex<Cache>>;

fn lock(cache: &SharedCache) -> std::sync::MutexGuard<'_, Cache> {
    cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn register<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    let cache = SharedCache::default();
    let (send, receive) = mpsc::channel::<Job>();
    let receive = Arc::new(Mutex::new(receive));
    for _ in 0..WORKERS {
        let (cache, receive) = (cache.clone(), receive.clone());
        thread::spawn(move || work(&cache, &receive));
    }
    builder.register_asynchronous_uri_scheme_protocol("icon", move |_, request: Request<Vec<u8>>, responder| {
        let Some((path, px, dir)) = parse(request.uri()) else { return responder.respond(missing()) };
        let key = classify(&path, dir);
        if let Some(png) = lock(&cache).icons.get(&(key.clone(), px)) {
            return responder.respond(found(png.clone()));
        }
        let _ = send.send(Job { key, path, px, responder });
    })
}

fn work(cache: &SharedCache, receive: &Mutex<mpsc::Receiver<Job>>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    loop {
        let Ok(job) = receive.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).recv() else { return };
        let cached = lock(cache).icons.get(&(job.key.clone(), job.px)).cloned();
        let Some(png) = cached.or_else(|| render(&job.key, &job.path, job.px)) else {
            job.responder.respond(missing());
            continue;
        };
        store(cache, &job, &png);
        job.responder.respond(found(png));
    }
}

fn store(cache: &SharedCache, job: &Job, png: &[u8]) {
    let mut cache = lock(cache);
    if matches!(job.key, Key::File(_)) {
        cache.file_bytes += png.len();
        if cache.file_bytes > MAX_FILE_BYTES {
            cache.icons.retain(|(key, _), _| matches!(key, Key::Ext(_)));
            cache.file_bytes = png.len();
        }
    }
    cache.icons.insert((job.key.clone(), job.px), png.to_vec());
}

fn found(png: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, "image/png")
        .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
        .body(png)
        .unwrap_or_default()
}

fn missing() -> Response<Vec<u8>> {
    Response::builder().status(404).body(Vec::new()).unwrap_or_default()
}

fn parse(uri: &Uri) -> Option<(String, u32, bool)> {
    let path = percent_encoding::percent_decode_str(uri.path().trim_start_matches('/')).decode_utf8().ok()?;
    let (mut px, mut dir) = (None, false);
    for (name, value) in uri.query().unwrap_or("").split('&').filter_map(|pair| pair.split_once('=')) {
        match name {
            "px" => px = value.parse::<u32>().ok().map(|px| px.clamp(16, 256)),
            "dir" => dir = value == "1",
            _ => {}
        }
    }
    (!path.is_empty()).then(|| (path.into_owned(), px.unwrap_or(32), dir))
}

fn extension(path: &str) -> String {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[dot + 1..].to_lowercase(),
        _ => String::new(),
    }
}

fn classify(path: &str, dir: bool) -> Key {
    let ext = extension(path);
    if dir || PER_FILE.contains(&ext.as_str()) { Key::File(path.to_lowercase()) } else { Key::Ext(ext) }
}

fn safe_to_read(key: &Key, path: &str) -> bool {
    if path.starts_with(r"\\") {
        return false;
    }
    match key {
        Key::Ext(_) => true,
        Key::File(_) => std::fs::symlink_metadata(path).is_ok_and(|md| {
            md.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) == 0
        }),
    }
}

fn render(key: &Key, path: &str, px: u32) -> Option<Vec<u8>> {
    if !safe_to_read(key, path) {
        return None;
    }
    let size = SIZE { cx: px as i32, cy: px as i32 };
    let bitmap = unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        factory.GetImage(size, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT).ok()?
    };
    let pixels = bgra_pixels(bitmap);
    let _ = unsafe { DeleteObject(bitmap.into()) };
    let (width, height, mut pixels) = pixels?;
    to_straight_rgba(&mut pixels);
    encode(width, height, &pixels)
}

fn bgra_pixels(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) == 0 {
            return None;
        }
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let dc = GetDC(None);
        let lines =
            GetDIBits(dc, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (lines == height).then_some((width as u32, height as u32, pixels))
    }
}

fn to_straight_rgba(pixels: &mut [u8]) {
    let no_alpha = pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        match pixel[3] {
            _ if no_alpha => pixel[3] = 255,
            0 | 255 => {}
            alpha => {
                for channel in &mut pixel[..3] {
                    *channel = (u32::from(*channel) * 255 / u32::from(alpha)).min(255) as u8;
                }
            }
        }
    }
}

fn encode(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(rgba).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_file_types_and_folders_get_their_own_icon() {
        assert_eq!(classify(r"C:\Apps\Tool.EXE", false), Key::File(r"c:\apps\tool.exe".into()));
        assert_eq!(classify(r"C:\Start\App.lnk", false), Key::File(r"c:\start\app.lnk".into()));
        assert_eq!(classify(r"C:\Users\me\Photos", true), Key::File(r"c:\users\me\photos".into()));
    }

    #[test]
    fn other_types_share_one_icon_per_extension() {
        assert_eq!(classify(r"C:\docs\Report.PDF", false), Key::Ext("pdf".into()));
        assert_eq!(classify(r"C:\src\Makefile", false), Key::Ext(String::new()));
        assert_eq!(classify(r"C:\src\.gitignore", false), Key::Ext(String::new()));
    }

    #[test]
    fn parses_encoded_path_and_size() {
        let uri: Uri = "http://icon.localhost/C%3A%5CUsers%5Cme%5Ca%20b.txt?px=30&dir=1".parse().unwrap();
        assert_eq!(parse(&uri), Some((r"C:\Users\me\a b.txt".into(), 30, true)));
        let uri: Uri = "http://icon.localhost/C%3A%5Cx?px=9999".parse().unwrap();
        assert_eq!(parse(&uri), Some((r"C:\x".into(), 256, false)));
        let uri: Uri = "http://icon.localhost/".parse().unwrap();
        assert_eq!(parse(&uri), None);
    }

    #[test]
    fn unpremultiplies_and_swaps_to_rgba() {
        let mut pixels = vec![10, 20, 30, 255, 0, 0, 0, 0, 50, 25, 0, 128];
        to_straight_rgba(&mut pixels);
        assert_eq!(pixels, vec![30, 20, 10, 255, 0, 0, 0, 0, 0, 49, 99, 128]);
    }

    #[test]
    fn renders_a_real_shell_icon_as_png() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let notepad = r"C:\Windows\System32\notepad.exe";
        let png = render(&classify(notepad, false), notepad, 30).expect("icon");
        assert_eq!(&png[1..4], b"PNG");
        let missing = r"C:\nope\missing.exe";
        assert!(render(&classify(missing, false), missing, 30).is_none());
    }

    #[test]
    fn bitmap_without_alpha_becomes_opaque() {
        let mut pixels = vec![1, 2, 3, 0, 4, 5, 6, 0];
        to_straight_rgba(&mut pixels);
        assert_eq!(pixels, vec![3, 2, 1, 255, 6, 5, 4, 255]);
    }
}
