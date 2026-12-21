# Pdf2md

PDF를 LLM이 적은 토큰으로 읽을 수 있는 Markdown으로 바꾸는 단일 실행 파일 CLI다. 디지털 글자는 text layer에서 평문으로 꺼내고, 그림과 스캔 페이지는 이미지 파일로 저장해서 Markdown에 링크로 남긴다. 변환은 전부 로컬에서 이루어지며, 실행 중에는 네트워크에 접근하지 않는다. 모델 파일이나 별도 런타임이 필요 없다.

- 엔진: [pdf_oxide](https://github.com/yfedoseev/pdf_oxide) (`MIT OR Apache-2.0`)
- 지원 OS: Linux x86_64(glibc 2.35 이상), Windows x86_64

## 왜 PDF를 바로 읽히지 않나

Claude에 PDF를 그대로 넣으면 페이지마다 두 가지를 함께 받는다([PDF support 문서](https://platform.claude.com/docs/en/build-with-claude/pdf-support), 2026-11 기준).

- 페이지에서 추출한 텍스트: 보통 페이지당 1,500~3,000토큰
- 페이지 전체를 그린 이미지: 페이지당 최대 1,568토큰

그림이 없는 글자뿐인 페이지도 이미지로 바뀌어 들어가므로, 텍스트 PDF도 페이지마다 이미지 토큰을 낸다.

pdf2md가 만든 Markdown에는 글자와 이미지 링크(`![image p.N](...)`)만 있다. 링크는 몇 토큰뿐이다. 에이전트는 그 그림이나 스캔 페이지의 내용이 필요할 때만 링크된 파일을 열고, 그때 그 이미지 하나의 토큰만 낸다. Markdown 안에 이미지를 base64로 넣지 않는 것도 같은 이유다. 그렇게 넣으면 이미지가 아니라 아주 긴 텍스트로 읽혀서 토큰이 훨씬 많이 들고, 모델은 그림을 보지도 못한다.

## 설치 (Claude Code plugin)

Claude Code에서 다음을 실행한다.

```
/plugin marketplace add dktmzdf/Pdf2md
/plugin install pdf2md@pdf2md
```

Claude Code 2.1.275 이상이면 한 줄로도 된다: `/plugin install pdf2md --marketplace dktmzdf/Pdf2md`

설치한 뒤 `/pdf2md`로 skill을 호출하면(예: `/pdf2md report.pdf 요약해줘`), 처음 한 번은 skill이 설치 스크립트를 실행한다. 스크립트는 OS에 맞는 바이너리를 GitHub Release에서 받아 검증한 뒤 `${CLAUDE_PLUGIN_DATA}/bin/`(`~/.claude/plugins/data/<plugin>/bin/`)에 설치한다. 이후 변환은 네트워크 없이 이루어진다. plugin을 업데이트하면 다음 호출 때 새 버전 바이너리로 바뀐다. plugin을 삭제하면 이 폴더도 지워진다.

### skill 동작

- **자동 호출**: `/pdf2md`라고 하지 않아도, 에이전트가 PDF 내용을 읽어야 한다고 판단하면 스스로 이 skill을 쓴다. 이때 결과는 사용자 폴더가 아니라 캐시(`~/.claude/plugins/data/<plugin>/out/`)에 쓴다. 그래서 PDF 옆에 파일이 생기지 않는다.
- **명시 호출**: `/pdf2md report.pdf 요약해줘`처럼 직접 부르면 결과를 PDF 옆에 남긴다.
- **읽을 대상**: 변환 결과의 마지막 줄 `summary:`가 `recommend md`면 `.md`를, `recommend pdf`면 원본 PDF를 읽는다(아래 [표준 출력](#표준-출력)). 표의 칸 구성이나 화면 배치가 필요한 질문이면 그 페이지만 원본 PDF로 읽는다.
- 자동 호출인지 명시 호출인지는 에이전트가 대화를 보고 판단한다. 드물게 반대로 판단하면 결과가 다른 곳(PDF 옆 또는 캐시)에 생길 뿐이다.

## 사용법

```sh
pdf2md <input.pdf> [--pages N|A-B] [--cache DIR]
```

- 출력: 입력 PDF와 같은 디렉터리에 확장자만 `.md`로 바꾼 파일을 만든다. 같은 이름의 파일이 있으면 확인 없이 덮어쓴다. 저장할 이미지가 있으면 같은 디렉터리에 `<PDF 이름>_images/` 폴더도 만든다.
- `--pages`: 변환할 페이지 범위다. 1부터 센다. 예: `--pages 3-5`, `--pages 4`. 생략하면 전체 페이지를 변환한다.
- `--cache DIR`: PDF 옆 대신 `DIR/<PDF 경로 해시 12자리>-<PDF 이름>/` 아래에 쓴다. 변환할 때마다 그 폴더를 비우고 새로 쓴다. 읽기 권고가 `recommend pdf`이면 아무것도 쓰지 않고 그 폴더도 지운다. skill의 자동 호출이 쓰는 옵션이다.

```sh
pdf2md report.pdf               # report.md (+ report_images/) 생성
pdf2md report.pdf --pages 3-5   # 3~5페이지만 변환
pdf2md report.pdf --cache ~/.cache/pdf2md   # 캐시 폴더에 생성
```

### 출력 형식

```
report.pdf
report.md            ← <!-- p.12 --> ... ![image p.12](report_images/p12_1.jpg)
report_images/
  p12_1.jpg
  p12_2.png
  p30_page.png
```

- 각 페이지 앞에 `<!-- p.N -->` 마커를 넣는다.
- 디지털 글자(text layer)는 서식 없는 평문으로 낸다. 제목(`#`), 굵게(`**`) 같은 서식 표시는 넣지 않는다. 같은 문단의 줄은 한 줄로 이어질 수 있다.
- 이미지:
  - 페이지 면적의 0.5% 이상인 이미지는 `<PDF 이름>_images/p<페이지>_<순번>`으로 저장하고, 그 자리에 `![image p.N](<PDF 이름>_images/파일)` 링크를 넣는다. 순번은 페이지 안에서 위에서 아래 순서다. 경로는 `.md` 기준 상대 경로이고, 공백이나 괄호가 있으면 `<...>`로 감싼다.
  - 스캔 페이지도 같다. 스캔 이미지가 저장되고, 그 페이지에는 링크만 남는다(이미지 밖의 머리글, 쪽 번호 같은 디지털 글자는 평문으로 나온다). 글자를 OCR로 읽지 않는다.
  - 맞닿거나 겹친 이미지는 하나로 합친다. 띠나 작은 타일로 나뉜 스캔도 이미지 한 장으로 저장된다(페이지를 렌더링해서 그 영역을 잘라낸다).
  - JPEG로 들어 있는 RGB/회색조 이미지는 원본 바이트를 그대로 `.jpg`로 쓴다. 나머지는 `.png`로 쓴다.
  - 0.5% 미만의 작은 이미지(로고, 아이콘)는 저장하지 않고 `[image p.N]` 한 줄만 남긴다.
  - text layer도 이미지도 없이 도형만 그려진 페이지(글자를 도형으로 그린 PDF 등)는 페이지 전체를 렌더링해서 `p<페이지>_page.png`로 저장한다. 아무것도 없는 빈 페이지는 저장하지 않는다.
  - 이미지 폴더에 같은 이름의 파일이 있으면 덮어쓴다. 다른 파일은 지우지 않는다.
- 표: text layer에서 인식한 표는 행마다 한 줄로, 칸은 공백으로 구분해 출력한다(`Apple  3  1.20`). `|` 표나 HTML 표로 내지 않는다.
- 머리글, 바닥글, 페이지 번호는 지우지 않는다.

### 표준 출력

```text
wrote /docs/lecture.md
saved 12 images to /docs/lecture_images
summary: pages 41, scan pages 0 (0%), recommend md (mostly text)
```

- 두 번째 줄은 저장한 이미지가 있을 때만 나온다.
- 마지막 `summary:` 줄은 항상 나온다. 변환한 페이지 수, 스캔 페이지 수와 비율, 읽기 권고를 담는다.
  - 스캔 페이지는 글자가 없고 저장한 이미지가 있는 페이지다(스캔, 표지, 도형으로 그린 글자).
  - 변환한 페이지가 3쪽 이하이면 `recommend pdf (3 pages or fewer)`다. 짧은 문서는 변환 결과를 읽는 이득이 작다.
  - 스캔 페이지가 60% 이상이면 `recommend pdf (mostly scanned)`다. 내용이 이미지 안에 있어서 결국 이미지를 다 열어야 하기 때문이다.
  - 그 외에는 `recommend md (mostly text)`다.
  - `--cache`로 실행했는데 `recommend pdf`이면 `summary:` 줄만 나온다.

### 종료 코드

| 코드 | 의미 |
|---|---|
| 0 | 성공 |
| 2 | 잘못된 인자 또는 페이지 범위 (예: 문서 페이지 수 초과, 알 수 없는 옵션) |
| 3 | 입력 PDF를 열 수 없음 (손상, 열람 암호) |
| 6 | 출력 `.md`나 이미지 파일을 쓸 수 없음 (권한, 같은 이름의 디렉터리나 파일 등) |

4와 5는 0.2.0까지 OCR 오류에 쓰던 번호라 비워 둔다. 변환에 실패하면(2, 3) 아무 파일도 만들지 않는다. 이미지는 `.md`보다 먼저 쓰므로, 이미지 쓰기에 실패하면 `.md`는 생기지 않는다(그 전에 쓴 이미지 파일은 남을 수 있다).

## 개발

```sh
cargo build --release
cargo test --release
```

- 설치 스크립트 테스트(`tests/install.rs`)는 GitHub Release를 로컬 HTTP 서버로 흉내 낸다.
- 네트워크 차단 테스트는 Linux의 `unshare -rn`을 쓴다.

### 릴리스

버전은 다음 네 곳이 같아야 한다. 다르면 release CI가 실패한다.

- `Cargo.toml`
- `.claude-plugin/plugin.json`
- `skills/pdf2md/scripts/install.sh`의 `VERSION`
- `skills/pdf2md/scripts/install.ps1`의 `$Version`

네 곳을 맞춘 뒤 `vX.Y.Z` 태그를 push하면 GitHub Actions(`.github/workflows/release.yml`)가 다음을 차례로 진행한다.

1. Linux x64와 Windows x64에서 빌드하고 테스트한다.
2. prerelease로 Release를 만든다.
3. 실제 설치 스크립트로 설치해서 검증한다.
4. 검증을 통과하면 정식 Release로 바꾼다.

## 알려진 한계

- 스캔 문서는 `.md`만으로는 내용을 검색하거나 요약할 수 없다. 에이전트가 페이지 이미지를 열어야 하고, 이미지마다 최대 약 1,600토큰이 든다.
- API가 큰 이미지를 줄여서 모델에 넣으므로, 스캔 속 작은 글자는 읽지 못할 수 있다(확인하지 않음).
- 원본 이미지를 그대로 저장하므로, PDF 안에서 돌리거나 뒤집어 그린 이미지는 저장된 파일에서 다른 방향일 수 있다.
- 이전 실행에서 만든 이미지 파일은 지우지 않는다. 같은 PDF를 고쳐서 다시 변환하면 쓰지 않는 이미지가 남을 수 있다(`--cache`는 매번 비우므로 해당 없음).
- 캐시 폴더는 자동으로 정리되지 않는다. 다른 PDF를 많이 다루면 `~/.claude/plugins/data/<plugin>/out/`이 커진다. 지워도 다음 변환 때 다시 만든다.
- PowerPoint로 만든 PDF는 단어마다 줄이 바뀌어 나온다. pdf_oxide 0.3.78이 구조 정보의 `/ActualText` 앞에 줄바꿈을 넣기 때문이다.
- PDF 파일 이름이 UTF-8이 아니면 링크 경로가 실제 폴더 이름과 다를 수 있다.
- 디지털 표의 글자가 칸이 붙은 한 줄(`Apple31.20Pear50.80`)로 한 번 더 나오는 경우가 있다.
- 단어 사이 공백을 글자 코드 없는 글리프로 넣은 PDF(Firefox 인쇄 PDF 등)는 단어가 붙어서 나온다.
- 페이지 트리의 `/Kids`가 간접 참조인 PDF(일부 calibre 전자책)는 페이지 번호가 어긋나고 렌더링에 실패한다. 이런 PDF는 `<!-- p.N -->`가 다른 페이지 내용을 담을 수 있고, 렌더링이 필요한 이미지(타일, 도형만 있는 페이지)는 `[image p.N]`으로 남는다. pdf_oxide 0.3.78의 문제다.

## 라이선스

pdf2md는 [MIT](LICENSE-MIT) 또는 [Apache-2.0](LICENSE-APACHE) 중 원하는 쪽을 골라 쓸 수 있다(이중 라이선스).
