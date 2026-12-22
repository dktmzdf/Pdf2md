//! PDF를 Markdown으로 변환한다. 디지털 글자는 text layer에서 평문으로 꺼내고,
//! 그림과 스캔은 이미지 파일로 저장해서 링크로 남긴다(replace-ocr-with-image-links).

use image::{DynamicImage, ImageFormat, RgbaImage};
use pdf_oxide::PdfDocument;
use pdf_oxide::converters::ConversionOptions;
use pdf_oxide::document::PageInfo;
use pdf_oxide::extractors::images::{PdfFilter, PdfImageHandle};
use pdf_oxide::rendering::{RenderOptions, render_page};
use std::fmt;
use std::io::Cursor;
use std::path::{Path, PathBuf};

/// 타일 이미지 크롭과 도형만 있는 페이지에 쓰는 렌더링 해상도.
const RENDER_DPI: u32 = 200;
/// 합친 이미지 영역이 페이지 면적의 이 비율보다 작으면(로고, 아이콘) 저장하지 않고 `[image p.N]`만 남긴다.
const MIN_IMAGE_AREA: f32 = 0.005;
/// `extract_images`의 기본 필터와 같게 이보다 작은 이미지는 아예 세지 않는다(design D5, spike 1.1).
const MIN_IMAGE_PIXELS: u32 = 8;
/// 렌더링 결과에서 RGB 중 하나라도 이 값보다 어두우면 무언가 그려진 픽셀로 본다(design D4).
const INK_LEVEL: u8 = 250;

/// 사각형 `(x0, y0, x1, y1)`. 렌더링 결과의 픽셀 좌표(왼쪽 위 원점)나 PDF 좌표(왼쪽 아래 원점)에 쓴다.
type Px = (f32, f32, f32, f32);

/// 변환 결과. 파일 쓰기는 호출하는 쪽이 성공한 뒤에 한다.
pub struct Conversion {
    pub markdown: String,
    /// `image_dir`에 쓸 `(파일 이름, 바이트)`. 비어 있으면 폴더를 만들지 않는다.
    pub images: Vec<(String, Vec<u8>)>,
    /// 변환한 페이지 수(범위를 줬으면 그 범위의 페이지 수).
    pub pages: usize,
    /// 평문이 없고 저장한 이미지가 있는 페이지 수(스캔, 표지, 도형 글자 페이지).
    pub scan_pages: usize,
}

/// 읽기 권고: `(원본 PDF를 직접 읽는 게 나은가, 이유)`(auto-invoke-skill design D1).
/// 짧은 문서는 skill 부대비용이 절감과 비슷하고, 스캔 위주 문서는 결국 이미지를 다 열어야 해서 절감이 없다.
pub fn recommend(pages: usize, scan_pages: usize) -> (bool, &'static str) {
    if pages <= 3 {
        (true, "3 pages or fewer")
    } else if scan_pages * 100 >= pages * 60 {
        (true, "mostly scanned")
    } else {
        (false, "mostly text")
    }
}

/// 표준 출력 마지막 줄(design D2). 비율은 소수점을 버린 정수 %다.
pub fn summary_line(pages: usize, scan_pages: usize) -> String {
    let (pdf, why) = recommend(pages, scan_pages);
    format!(
        "summary: pages {pages}, scan pages {scan_pages} ({}%), recommend {} ({why})",
        scan_pages * 100 / pages.max(1),
        if pdf { "pdf" } else { "md" }
    )
}

/// 캐시 하위 폴더: `<캐시 폴더>/<입력 절대경로 FNV-1a 해시 12자리>-<PDF 이름>`(design D3).
/// 표준 `DefaultHasher`는 Rust 버전마다 결과가 바뀔 수 있어서 직접 계산한다.
pub fn cache_dir(cache_root: &Path, pdf: &Path) -> PathBuf {
    let abs = std::fs::canonicalize(pdf).unwrap_or_else(|_| pdf.to_path_buf());
    let mut h: u64 = 0xcbf29ce484222325;
    for b in os_bytes(abs.as_os_str()) {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    let mut name = std::ffi::OsString::from(format!("{:016x}-", h)[4..].to_string());
    name.push(pdf.file_stem().unwrap_or_default());
    cache_root.join(name)
}

#[cfg(unix)]
fn os_bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    s.as_bytes().to_vec()
}

#[cfg(windows)]
fn os_bytes(s: &std::ffi::OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().flat_map(u16::to_le_bytes).collect()
}

#[derive(Debug)]
pub enum Error {
    /// 잘못된 CLI 입력. 예: 형식이 틀리거나 문서 범위를 넘는 페이지 범위.
    Usage(String),
    /// 입력 PDF를 열거나 읽을 수 없다(손상, 열람 암호).
    Unreadable(String),
    /// 변환은 했지만 `.md`나 이미지 파일을 쓸 수 없다.
    Write(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Usage(m) | Error::Unreadable(m) | Error::Write(m) => f.write_str(m),
        }
    }
}

/// `N` 또는 `A-B` 형식의 페이지 범위를 읽는다(1부터 세고, 끝 포함).
pub fn parse_range(s: &str) -> Result<(usize, usize), Error> {
    let bad = || Error::Usage(format!("invalid page range '{s}' (expected N or A-B)"));
    let (a, b) = s.split_once('-').unwrap_or((s, s));
    let (a, b): (usize, usize) = (
        a.trim().parse().map_err(|_| bad())?,
        b.trim().parse().map_err(|_| bad())?,
    );
    if a == 0 || a > b {
        return Err(bad());
    }
    Ok((a, b))
}

/// 이미지 폴더: PDF와 같은 디렉터리의 `<PDF 이름>_images`. 이름은 OS 바이트 그대로 둔다.
pub fn image_dir(pdf: &Path) -> PathBuf {
    let mut name = pdf.file_stem().unwrap_or_default().to_os_string();
    name.push("_images");
    pdf.with_file_name(name)
}

/// PDF의 지정 범위(없으면 전체)를 Markdown으로 바꾼다.
pub fn convert(pdf: &Path, range: Option<(usize, usize)>) -> Result<Conversion, Error> {
    let unreadable =
        |e: &dyn fmt::Display| Error::Unreadable(format!("cannot read {}: {e}", pdf.display()));
    let doc = PdfDocument::open(pdf).map_err(|e| unreadable(&e))?;
    // 사용자 암호가 빈 문자열인 암호화 PDF는 읽을 수 있다. 실제 열람 암호가 있을 때만 거부한다.
    if doc.is_encrypted() && !doc.authenticate(b"").unwrap_or(false) {
        return Err(Error::Unreadable(format!(
            "{} is password protected",
            pdf.display()
        )));
    }
    let count = doc.page_count().map_err(|e| unreadable(&e))?;
    let (first, last) = range.unwrap_or((1, count));
    if last > count {
        return Err(Error::Usage(format!(
            "page range {first}-{last} exceeds page count {count}"
        )));
    }
    // 링크에 넣는 폴더 이름. UTF-8이 아닌 이름은 손실 변환된다(design D6, 알려진 한계).
    let dir_name = image_dir(pdf)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    let opts = ConversionOptions::default();
    let mut markdown = String::new();
    let mut images = Vec::new();
    let mut scan_pages = 0;
    for p in first - 1..last {
        let n = p + 1;
        markdown.push_str(&format!("<!-- p.{n} -->\n\n"));
        // to_markdown 대신 서식 없는 평문을 쓴다. to_markdown은 Type 3 글꼴에서 문장을 조각내고
        // 상자 레이아웃을 가짜 표로 만든다(simplify-text-extraction design D1).
        let body = doc
            .to_plain_text(p, &opts)
            .map_err(|e| unreadable(&e))?
            .trim_end()
            .to_string();
        if !body.is_empty() {
            markdown.push_str(&body);
            markdown.push_str("\n\n");
        }
        let mut page = PageImages::collect(&doc, p).map_err(|e| unreadable(&e))?;
        let mut saved = page.save(&doc, p);
        if body.trim().is_empty() && page.handles.is_empty() {
            // text layer도 이미지도 없는 페이지: 도형으로 그린 글자일 수 있으니 페이지를 그려 본다(design D4).
            saved.extend(render_whole_page(&doc, p).map(|b| (format!("p{n}_page.png"), b)));
        }
        if body.trim().is_empty() && !saved.is_empty() {
            scan_pages += 1;
        }
        for (name, bytes) in saved {
            markdown.push_str(&image_link(n, &dir_name, &name));
            markdown.push_str("\n\n");
            images.push((name, bytes));
        }
        for _ in 0..page.small + page.failed {
            markdown.push_str(&format!("[image p.{n}]\n\n"));
        }
    }
    Ok(Conversion {
        markdown,
        images,
        pages: last + 1 - first,
        scan_pages,
    })
}

/// 한 페이지의 이미지를 영역으로 나눈 결과(design D2).
struct PageImages<'d> {
    handles: Vec<PdfImageHandle<'d>>,
    /// 저장할 영역과 그 안의 이미지 번호. 위에서 아래 순서.
    big: Vec<(Px, Vec<usize>)>,
    /// 저장하지 않는 작은 이미지 수.
    small: usize,
    /// 저장하려다 실패해서 placeholder로 돌린 이미지 수. `save` 뒤에 채워진다.
    failed: usize,
    info: PageInfo,
}

impl<'d> PageImages<'d> {
    /// 이미지를 디코딩하지 않고 위치만 읽어 영역을 나눈다.
    fn collect(doc: &'d PdfDocument, p: usize) -> pdf_oxide::error::Result<Self> {
        let info = doc.get_page_info(p)?;
        let handles: Vec<_> = doc
            .page_image_handles(p)
            .unwrap_or_default()
            .into_iter()
            .filter(|h| h.width >= MIN_IMAGE_PIXELS && h.height >= MIN_IMAGE_PIXELS)
            .collect();
        let regions = handles
            .iter()
            .enumerate()
            .map(|(i, h)| {
                let b = h.bbox;
                ((b.x, b.y, b.x + b.width, b.y + b.height), vec![i])
            })
            .collect();
        let (big, small) = split_regions(merge_regions(regions), render_box(&info));
        Ok(Self {
            handles,
            big,
            small,
            failed: 0,
            info,
        })
    }

    /// 저장할 영역마다 `(파일 이름, 바이트)`를 만든다. 만들지 못한 영역은 이미지마다 placeholder로 돌린다.
    fn save(&mut self, doc: &PdfDocument, p: usize) -> Vec<(String, Vec<u8>)> {
        let mut rendered: Option<Option<RgbaImage>> = None; // 타일 영역이 있을 때만 한 번 렌더링한다
        let mut out = Vec::new();
        for (r, idx) in &self.big {
            let made = if let [i] = idx[..] {
                single_image(&self.handles[i])
            } else {
                let page = rendered.get_or_insert_with(|| render(doc, p));
                page.as_ref().and_then(|pg| crop_png(pg, *r, &self.info))
            };
            match made {
                Some((ext, bytes)) => {
                    out.push((format!("p{}_{}.{ext}", p + 1, out.len() + 1), bytes))
                }
                None => {
                    eprintln!("warning: could not save an image on page {}", p + 1);
                    self.failed += idx.len();
                }
            }
        }
        out
    }
}

/// 이미지 하나를 파일 바이트로 만든다. RGB/회색조 JPEG는 원본 그대로, 나머지는 PNG(design D3).
fn single_image(h: &PdfImageHandle) -> Option<(&'static str, Vec<u8>)> {
    if h.filter_chain == [PdfFilter::DCTDecode] && h.color_space.components() != 4 {
        return h.raw_compressed_bytes().ok().map(|b| ("jpg", b));
    }
    h.decode()
        .and_then(|img| img.to_png_bytes())
        .ok()
        .map(|b| ("png", b))
}

fn render(doc: &PdfDocument, p: usize) -> Option<RgbaImage> {
    render_page(doc, p, &RenderOptions::with_dpi(RENDER_DPI).as_raw())
        .ok()
        .and_then(|r| RgbaImage::from_raw(r.width, r.height, r.data))
}

/// 렌더링한 페이지에서 PDF 좌표의 영역 `r`을 잘라 PNG로 만든다(타일로 나뉜 이미지).
fn crop_png(page: &RgbaImage, r: Px, info: &PageInfo) -> Option<(&'static str, Vec<u8>)> {
    let px = to_raster(
        (r.0, r.1, r.2 - r.0, r.3 - r.1),
        render_box(info),
        info.rotation,
        page.dimensions(),
    );
    let (x, y) = (px.0.max(0.0) as u32, px.1.max(0.0) as u32);
    if x >= page.width() || y >= page.height() {
        return None;
    }
    let w = ((px.2 - px.0) as u32).min(page.width() - x);
    let h = ((px.3 - px.1) as u32).min(page.height() - y);
    if w == 0 || h == 0 {
        return None;
    }
    let crop = image::imageops::crop_imm(page, x, y, w, h).to_image();
    png(crop).map(|b| ("png", b))
}

/// 도형만 있는 페이지를 그려서 PNG로 만든다. 아무것도 그려지지 않았으면 `None`.
fn render_whole_page(doc: &PdfDocument, p: usize) -> Option<Vec<u8>> {
    let page = render(doc, p)?;
    has_ink(page.as_raw()).then(|| png(page)).flatten()
}

fn png(img: RgbaImage) -> Option<Vec<u8>> {
    // 렌더러가 흰 배경을 칠하므로 알파는 버린다(파일이 작아진다).
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(img).to_rgb8())
        .write_to(&mut buf, ImageFormat::Png)
        .ok()?;
    Some(buf.into_inner())
}

/// RGBA 픽셀 중 흰색이 아닌(무언가 그려진) 것이 있는가.
fn has_ink(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4)
        .any(|px| px[3] > 0 && px[..3].iter().any(|&c| c < INK_LEVEL))
}

/// `![image p.N](폴더/파일)`. 경로에 공백·괄호·꺾쇠가 있으면 `<...>`로 감싼다(design D6).
/// 퍼센트 인코딩은 쓰지 않는다. 에이전트가 경로를 그대로 파일 열기에 넘길 수 있게 하려는 것이다.
fn image_link(page: usize, dir: &str, file: &str) -> String {
    let path = format!("{dir}/{file}");
    if path.contains([' ', '(', ')', '<', '>']) {
        let path = path.replace('<', "\\<").replace('>', "\\>");
        format!("![image p.{page}](<{path}>)")
    } else {
        format!("![image p.{page}]({path})")
    }
}

/// 영역을 저장할 것(면적 비율 `MIN_IMAGE_AREA` 이상, 위에서 아래 순서)과 작은 이미지 수로 나눈다.
fn split_regions(regions: Vec<(Px, Vec<usize>)>, page: Px) -> (Vec<(Px, Vec<usize>)>, usize) {
    let page_area = (page.2 - page.0) * (page.3 - page.1);
    let (mut big, small): (Vec<_>, Vec<_>) = regions
        .into_iter()
        .partition(|(r, _)| (r.2 - r.0) * (r.3 - r.1) >= MIN_IMAGE_AREA * page_area);
    // PDF 좌표는 위로 갈수록 y가 크다. 위쪽 변이 높은 영역부터.
    big.sort_by(|a, b| b.0.3.total_cmp(&a.0.3));
    (big, small.iter().map(|(_, i)| i.len()).sum())
}

/// 렌더러가 그리는 페이지 영역: MediaBox ∩ CropBox, 둘이 겹치지 않으면 MediaBox.
/// pdf_oxide 0.3.78의 `rendering::page_render_box`(crate 내부 전용)를 그대로 옮긴 것이라,
/// pdf_oxide를 올릴 때 같은지 다시 확인해야 한다. PDF 좌표의 `(x0, y0, x1, y1)`을 돌려준다.
fn render_box(info: &PageInfo) -> Px {
    let m = &info.media_box;
    let media = (m.x, m.y, m.x + m.width, m.y + m.height);
    let Some(c) = &info.crop_box else {
        return media;
    };
    let b = (
        c.x.max(media.0),
        c.y.max(media.1),
        (c.x + c.width).min(media.2),
        (c.y + c.height).min(media.3),
    );
    if b.2 <= b.0 || b.3 <= b.1 { media } else { b }
}

/// PDF 좌표의 사각형 `(x, y, w, h)`(왼쪽 아래 원점)를 렌더링 결과의 픽셀 좌표(왼쪽 위 원점)로 바꾼다.
/// `page`는 `render_box`가 돌려준 렌더링 영역이다. 렌더러가 `/Rotate`를 시계 방향으로 적용하므로
/// 여기서도 똑같이 돌린다. 렌더러가 메모리 한도 때문에 DPI를 낮출 수 있어서, 배율은 렌더링 결과 크기에서 계산한다.
fn to_raster(r: (f32, f32, f32, f32), page: Px, rot: i32, raster: (u32, u32)) -> Px {
    let rot = rot.rem_euclid(360);
    let (w0, h0) = if rot % 180 == 0 {
        raster
    } else {
        (raster.1, raster.0)
    };
    let (w0, h0) = (w0 as f32, h0 as f32);
    let s = w0 / (page.2 - page.0);
    let map = |x: f32, y: f32| {
        let (u, v) = ((x - page.0) * s, (page.3 - y) * s);
        match rot {
            90 => (h0 - v, u),
            180 => (w0 - u, h0 - v),
            270 => (v, w0 - u),
            _ => (u, v),
        }
    };
    let (a, b) = (map(r.0, r.1), map(r.0 + r.2, r.1 + r.3));
    (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
}

/// 겹치거나 맞닿은 영역을 하나로 합친다(띠나 타일로 나뉜 이미지가 한 영역이 됨).
/// 합친 영역마다 들어간 이미지 번호를 모아 둔다.
fn merge_regions(regions: Vec<(Px, Vec<usize>)>) -> Vec<(Px, Vec<usize>)> {
    const SLACK: f32 = 1.0;
    let mut merged: Vec<(Px, Vec<usize>)> = Vec::new();
    for (mut q, mut ids) in regions {
        while let Some(i) = merged.iter().position(|(m, _)| {
            q.0 <= m.2 + SLACK && m.0 <= q.2 + SLACK && q.1 <= m.3 + SLACK && m.1 <= q.3 + SLACK
        }) {
            let (m, k) = merged.remove(i);
            q = (q.0.min(m.0), q.1.min(m.1), q.2.max(m.2), q.3.max(m.3));
            ids.extend(k);
        }
        merged.push((q, ids));
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_parsing() {
        assert_eq!(parse_range("3-5").unwrap(), (3, 5));
        assert_eq!(parse_range("4").unwrap(), (4, 4));
        for bad in ["0-2", "5-3", "a", "1-", ""] {
            assert!(parse_range(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn raster_mapping_follows_page_rotation() {
        // 100x200pt 페이지를 2 px/pt로 렌더링. 왼쪽 아래 모서리의 10x20pt 사각형.
        let media = (0.0, 0.0, 100.0, 200.0);
        let rect = (0.0, 0.0, 10.0, 20.0);
        assert_eq!(
            to_raster(rect, media, 0, (200, 400)),
            (0.0, 360.0, 20.0, 400.0)
        );
        // 시계 방향 90도: 페이지의 왼쪽 아래가 렌더링 결과의 왼쪽 위로 간다.
        assert_eq!(
            to_raster(rect, media, 90, (400, 200)),
            (0.0, 0.0, 40.0, 20.0)
        );
        assert_eq!(
            to_raster(rect, media, 180, (200, 400)),
            (180.0, 0.0, 200.0, 40.0)
        );
        assert_eq!(
            to_raster(rect, media, 270, (400, 200)),
            (360.0, 180.0, 400.0, 200.0)
        );
        assert_eq!(
            to_raster(rect, media, -90, (400, 200)),
            to_raster(rect, media, 270, (400, 200))
        );
    }

    #[test]
    fn raster_mapping_uses_the_rendered_box_origin() {
        // CropBox (50,300)-(545,700)을 1 px/pt로 렌더링. (60,500)의 100x50 사각형은
        // 렌더링 결과 왼쪽 위에서 x = 60-50 = 10, y = 700-550 = 150에 있다.
        assert_eq!(
            to_raster(
                (60.0, 500.0, 100.0, 50.0),
                (50.0, 300.0, 545.0, 700.0),
                0,
                (495, 400)
            ),
            (10.0, 150.0, 110.0, 200.0)
        );
    }

    #[test]
    fn render_box_is_media_and_crop_intersection() {
        use pdf_oxide::geometry::Rect;
        let media = Rect::new(0.0, 0.0, 595.0, 842.0);
        let info = |crop| PageInfo {
            media_box: media,
            crop_box: crop,
            rotation: 0,
        };
        assert_eq!(render_box(&info(None)), (0.0, 0.0, 595.0, 842.0));
        assert_eq!(
            render_box(&info(Some(Rect::new(50.0, 300.0, 495.0, 400.0)))),
            (50.0, 300.0, 545.0, 700.0)
        );
        // 겹치지 않으면 렌더러처럼 MediaBox를 쓴다.
        assert_eq!(
            render_box(&info(Some(Rect::new(700.0, 900.0, 10.0, 10.0)))),
            (0.0, 0.0, 595.0, 842.0)
        );
    }

    #[test]
    fn touching_tiles_merge_and_keep_image_ids() {
        let tiles: Vec<(Px, Vec<usize>)> = (0..4)
            .map(|i| ((i as f32 * 10.0, 0.0, (i + 1) as f32 * 10.0, 10.0), vec![i]))
            .collect();
        let far = ((500.0, 500.0, 505.0, 505.0), vec![4]);
        let merged = merge_regions(tiles.into_iter().chain([far.clone()]).collect());
        assert_eq!(merged.len(), 2);
        let tiles = merged.iter().find(|(r, _)| r.0 == 0.0).unwrap();
        assert_eq!(tiles.0, (0.0, 0.0, 40.0, 10.0));
        let mut ids = tiles.1.clone();
        ids.sort();
        assert_eq!(ids, [0, 1, 2, 3]);
        assert!(merged.contains(&far));
    }

    #[test]
    fn regions_split_by_area_and_sort_top_down() {
        // 100x100 페이지: 0.5% = 50pt². 0.4%(40pt²)는 작은 이미지, 10%와 타일 합친 영역은 저장.
        let page = (0.0, 0.0, 100.0, 100.0);
        let small = ((0.0, 0.0, 10.0, 4.0), vec![0]);
        let low = ((0.0, 10.0, 50.0, 30.0), vec![1]); // 10%, 아래쪽
        let high = ((0.0, 60.0, 40.0, 90.0), vec![2, 3, 4, 5]); // 타일 4개, 위쪽
        let (big, n_small) = split_regions(vec![small, low.clone(), high.clone()], page);
        assert_eq!(n_small, 1);
        assert_eq!(big, vec![high, low]);
    }

    #[test]
    fn links_wrap_paths_with_spaces() {
        assert_eq!(
            image_link(2, "doc_images", "p2_1.png"),
            "![image p.2](doc_images/p2_1.png)"
        );
        assert_eq!(
            image_link(3, "my report (1)_images", "p3_1.jpg"),
            "![image p.3](<my report (1)_images/p3_1.jpg>)"
        );
    }

    #[test]
    fn ink_means_a_non_white_pixel() {
        assert!(!has_ink(&[255, 255, 255, 255, 250, 252, 255, 255]));
        assert!(has_ink(&[255, 255, 255, 255, 30, 30, 30, 255]));
        assert!(!has_ink(&[0, 0, 0, 0])); // 완전 투명
    }

    #[test]
    fn image_dir_sits_next_to_the_pdf() {
        assert_eq!(
            image_dir(Path::new("/docs/my report.pdf")),
            Path::new("/docs/my report_images")
        );
    }

    #[test]
    fn recommendation_rules() {
        assert_eq!(recommend(3, 0), (true, "3 pages or fewer"));
        assert_eq!(recommend(4, 0), (false, "mostly text"));
        assert_eq!(recommend(10, 6), (true, "mostly scanned"));
        assert_eq!(recommend(10, 5), (false, "mostly text"));
        assert_eq!(recommend(262, 262), (true, "mostly scanned"));
        assert_eq!(
            summary_line(262, 262),
            "summary: pages 262, scan pages 262 (100%), recommend pdf (mostly scanned)"
        );
        assert_eq!(
            summary_line(80, 8),
            "summary: pages 80, scan pages 8 (10%), recommend md (mostly text)"
        );
    }

    #[test]
    fn cache_dir_is_stable_and_unique_per_path() {
        let root = Path::new("/cache");
        let a = cache_dir(root, Path::new("/nonexistent/a/report.pdf"));
        let b = cache_dir(root, Path::new("/nonexistent/b/report.pdf"));
        assert_eq!(a, cache_dir(root, Path::new("/nonexistent/a/report.pdf")));
        assert_ne!(a, b);
        let name = a.file_name().unwrap().to_str().unwrap();
        assert!(a.starts_with(root));
        assert_eq!(name.len(), 12 + "-report".len(), "{name}");
        assert!(name.ends_with("-report") && name[..12].bytes().all(|c| c.is_ascii_hexdigit()));
    }
}
