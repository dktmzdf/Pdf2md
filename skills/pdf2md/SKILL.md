---
name: pdf2md
description: PDF 내용을 읽어야 할 때(요약, 질문, 검색, 번역, 여러 PDF 처리) 쓴다. PDF를 로컬에서 Markdown으로 바꿔서 읽으므로, PDF를 직접 넣을 때보다 토큰이 크게 준다. 그림과 스캔은 이미지 파일 링크로 남는다. 변환 결과가 짧은 문서나 스캔 위주라고 알려 주면 원본 PDF를 직접 읽는다.
---

# pdf2md

PDF를 읽어야 할 때는 먼저 `pdf2md` 실행 파일로 변환한다. 실행 파일이 표준 출력 마지막 줄(`summary:`)에서 `.md`를 읽을지 원본 PDF를 읽을지 알려 준다. 목적은 토큰 절약이다.

네트워크는 1단계의 설치 스크립트가 처음 설치하거나 버전이 바뀌었을 때만 쓴다. 변환 자체는 전부 로컬에서 이루어진다.

## 경로

- 데이터 폴더: `${CLAUDE_PLUGIN_DATA}`. plugin을 업데이트해도 유지된다.
- 실행 파일: `${CLAUDE_PLUGIN_DATA}/bin/pdf2md`. Windows에서는 `${CLAUDE_PLUGIN_DATA}/bin/pdf2md.exe`다.
- 자동 호출 때 쓰는 캐시: `${CLAUDE_PLUGIN_DATA}/out`
- 설치 스크립트: `${CLAUDE_SKILL_DIR}/scripts/install.sh`(Linux), `${CLAUDE_SKILL_DIR}/scripts/install.ps1`(Windows)

## 절차

1. **설치 확인**: 변환할 때마다 먼저 OS에 맞는 설치 스크립트를 실행한다. 이미 최신이면 스크립트는 아무것도 받지 않고 바로 끝난다. 경로는 따옴표로 감싼다.
   - Linux:
     ```sh
     sh "${CLAUDE_SKILL_DIR}/scripts/install.sh" "${CLAUDE_PLUGIN_DATA}"
     ```
   - Windows: Bash 도구(Git Bash)든 PowerShell 도구든 같은 명령을 쓴다.
     ```sh
     powershell -NoProfile -ExecutionPolicy Bypass -File "${CLAUDE_SKILL_DIR}/scripts/install.ps1" "${CLAUDE_PLUGIN_DATA}"
     ```
   - 종료 코드가 0이 아니면 아래 "실패 처리"를 따른다.
2. 사용자 요청에서 PDF 경로를 확인한다. 경로가 모호하면 사용자에게 묻는다.
3. 사용자가 특정 페이지만 언급했으면 `--pages`로 넘긴다(예: 3~5페이지 → `--pages 3-5`, 4페이지 → `--pages 4`). 언급이 없으면 옵션 없이 전체를 변환한다.
4. **호출 방식에 따라** 실행한다. 경로는 따옴표로 감싼다.
   - 사용자가 `/pdf2md`(Codex는 `$pdf2md`)로 이 skill을 직접 불렀으면, 결과를 PDF 옆에 남긴다.
     ```sh
     "${CLAUDE_PLUGIN_DATA}/bin/pdf2md" "<pdf 경로>" [--pages A-B]
     ```
   - 사용자가 부르지 않았는데 네가 판단해서 이 skill을 골랐으면, 사용자 폴더에 파일을 만들지 않도록 캐시에 쓴다.
     ```sh
     "${CLAUDE_PLUGIN_DATA}/bin/pdf2md" "<pdf 경로>" [--pages A-B] --cache "${CLAUDE_PLUGIN_DATA}/out"
     ```
   - 사용자가 결과 파일을 PDF 옆에 남겨 달라고 하면 `--cache` 없이 실행한다.
5. 표준 출력 **마지막 줄** `summary: ... recommend md|pdf (이유)`를 보고 읽을 대상을 고른다.
   - `recommend md`: `wrote` 줄에 나온 `.md`를 읽는다(6단계).
   - `recommend pdf`: 원본 PDF를 직접 읽는다. 3쪽 이하이거나 스캔 위주라서 `.md`를 읽는 이득이 없는 경우다. 사용자 요청에 필요한 페이지만 읽는다(Claude Code Read 도구는 `pages`로 한 번에 20쪽까지). 캐시에 실행했으면 `.md`가 만들어지지 않는다.
   - 원본 PDF를 직접 읽을 수 없는 환경이면 권고와 상관없이 `.md`를 쓴다. 캐시 실행에서 `recommend pdf`라 `.md`가 없으면, 사용자에게 알리고 PDF 옆에 변환해도 되는지 묻는다.
6. `.md`를 읽을 때:
   - 각 페이지는 `<!-- p.N -->`으로 시작한다. 파일이 크면 필요한 페이지 구간만 나눠 읽는다.
   - `![image p.N](경로)`는 그림이나 스캔을 저장한 이미지 파일이다. 경로는 `.md`와 같은 폴더 기준 상대 경로다(보통 `<PDF 이름>_images/...`). 경로가 `<...>`로 감싸져 있으면 꺾쇠를 빼고 쓴다.
   - 이미지는 **사용자의 요청에 답하는 데 그 내용이 필요할 때만** Read 도구로 연다. 링크된 이미지를 습관적으로 모두 열지 않는다. 이미지 하나를 열 때마다 이미지 토큰이 든다.
   - 페이지 구간에 텍스트가 거의 없고 이미지 링크만 있으면 스캔 페이지다. 그 페이지 내용은 이미지 안에 있다. 그 페이지 내용이 필요하면 이미지를 연다.
   - `[image p.N]`은 저장하지 않은 작은 이미지(로고, 아이콘)가 있던 자리다. 내용은 알 수 없다.
   - 표의 칸 구성이나 화면 배치처럼 페이지 모양이 답에 필요하면, 그 페이지만 원본 PDF로 직접 읽어도 된다.

## 하지 말 것

- 5단계의 `recommend pdf`나 6단계의 배치 예외가 아니면 원본 PDF를 직접 읽지 않는다. 설치나 변환에 실패했을 때도 PDF 직접 읽기로 대체하지 않는다.
- 변환을 위해 외부 서비스, 웹 API, 다른 OCR 도구를 쓰지 않는다. 설치 스크립트 말고는 아무것도 내려받거나 설치하지 않는다.

## 실패 처리

실패하면 원인과 해결 방법을 사용자에게 알리고 멈춘다. PDF 직접 읽기로 대체하지 않는다. 어떤 실패든 스크립트나 CLI의 표준 에러 메시지(`pdf2md install: ...`, `error: ...`)를 그대로 보여준다.

| 상황 | 사용자에게 알릴 내용 |
|---|---|
| 설치 스크립트 실패: `unsupported platform` | 이 OS는 아직 지원하지 않는다(지원: Linux x64, Windows x64) |
| 설치 스크립트 실패: `download failed` | 설치 파일을 내려받지 못했다. 네트워크 연결을 확인하라. 메시지의 주소를 함께 보여준다 |
| 설치 스크립트 실패: `checksum mismatch` | 내려받은 파일이 검증을 통과하지 못해 설치하지 않았다. 잠시 뒤 다시 시도하라 |
| 종료 코드 2 | 페이지 범위가 잘못되었거나 문서 페이지 수를 넘었다 |
| 종료 코드 3 | 입력 PDF를 열 수 없다. 손상되었거나 열람 암호가 걸려 있다 |
| 종료 코드 6 | PDF는 정상이지만 결과 `.md`나 이미지 파일을 쓸 수 없다. 출력 위치의 쓰기 권한이나 같은 이름의 폴더·파일을 확인하라 |
