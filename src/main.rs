use pdf2md::{Error, cache_dir, convert, image_dir, parse_range, recommend, summary_line};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: pdf2md <input.pdf> [--pages N|A-B] [--cache DIR] | --version";

/// 오류 종류를 종료 코드로 바꾼다. README와 SKILL.md의 종료 코드 표와 같아야 한다.
/// 4, 5는 OCR을 쓰던 0.2.0까지의 번호라 비워 둔다(replace-ocr-with-image-links design D1).
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(match e {
                Error::Usage(_) => 2,
                Error::Unreadable(_) => 3,
                Error::Write(_) => 6,
            })
        }
    }
}

fn run() -> Result<(), Error> {
    // String이 아니라 OsString으로 받는다. 파일 이름이 UTF-8이 아닐 수 있다(Linux는 아무 바이트나 허용).
    let mut args = std::env::args_os().skip(1);
    let (mut input, mut range, mut cache) = (None, None, None);
    while let Some(a) = args.next() {
        let shown = a.to_string_lossy().into_owned();
        match a.to_str() {
            Some("--cache") => {
                let v = args
                    .next()
                    .ok_or_else(|| Error::Usage(format!("{shown} needs a value\n{USAGE}")))?;
                cache = Some(PathBuf::from(v));
            }
            Some("--pages") => {
                let v = args
                    .next()
                    .ok_or_else(|| Error::Usage(format!("{shown} needs a value\n{USAGE}")))?;
                let v = v
                    .to_str()
                    .ok_or_else(|| Error::Usage(format!("invalid page range {v:?}")))?;
                range = Some(parse_range(v)?);
            }
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return Ok(());
            }
            // 설치 스크립트가 plugin 버전과 비교하는 데 쓴다. PDF는 읽지 않는다.
            Some("--version") => {
                println!("pdf2md {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ if input.is_none() && !shown.starts_with("--") => input = Some(PathBuf::from(a)),
            _ => {
                return Err(Error::Usage(format!(
                    "unexpected argument '{shown}'\n{USAGE}"
                )));
            }
        }
    }
    let input = input.ok_or_else(|| Error::Usage(USAGE.to_string()))?;

    let conv = convert(&input, range)?;
    let summary = summary_line(conv.pages, conv.scan_pages);
    // 변환이 성공한 뒤에만 쓴다. 이미지를 먼저 쓰고 `.md`를 마지막에 쓴다(design D6).
    let cannot =
        |p: &Path, e: std::io::Error| Error::Write(format!("cannot write {}: {e}", p.display()));
    let (out, dir) = match &cache {
        None => (input.with_extension("md"), image_dir(&input)),
        Some(root) => {
            // 변환할 때마다 비우고, 권고가 pdf면 아무것도 남기지 않는다(auto-invoke-skill design D3).
            let sub = cache_dir(root, &input);
            match std::fs::remove_dir_all(&sub) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(cannot(&sub, e)),
                _ => {}
            }
            if recommend(conv.pages, conv.scan_pages).0 {
                println!("{summary}");
                return Ok(());
            }
            std::fs::create_dir_all(&sub).map_err(|e| cannot(&sub, e))?;
            let name = Path::new(input.file_name().unwrap_or_default());
            (
                sub.join(name).with_extension("md"),
                sub.join(image_dir(name)),
            )
        }
    };
    if !conv.images.is_empty() {
        std::fs::create_dir_all(&dir).map_err(|e| cannot(&dir, e))?;
        for (name, bytes) in &conv.images {
            let path = dir.join(name);
            std::fs::write(&path, bytes).map_err(|e| cannot(&path, e))?;
        }
    }
    std::fs::write(&out, &conv.markdown).map_err(|e| cannot(&out, e))?;
    println!("wrote {}", out.display());
    if !conv.images.is_empty() {
        println!("saved {} images to {}", conv.images.len(), dir.display());
    }
    println!("{summary}");
    Ok(())
}
