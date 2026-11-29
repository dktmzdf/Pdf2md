#!/bin/sh
# pdf2md 바이너리를 <data-dir>/bin/ 아래에 설치한다(Linux x86_64 전용).
# 사용법: install.sh <data-dir>      (skill은 <data-dir>로 ${CLAUDE_PLUGIN_DATA}를 넘긴다)
# - 이미 같은 버전이 설치되어 있으면 아무것도 받지 않는다(네트워크 없음).
# - 바이너리 압축은 같은 Release의 SHA256SUMS로 검증한다.
# - 검증을 통과한 파일만 제자리로 옮기므로, 실패해도 기존 정상 바이너리는 그대로 남는다.
set -eu

VERSION=0.3.0 # Cargo.toml, .claude-plugin/plugin.json, install.ps1과 같아야 한다(release CI가 확인)
REPO=dktmzdf/Pdf2md
# 테스트에서 로컬 서버로 바꿔 끼우기 위한 값. 평소에는 실제 주소를 쓴다.
RELEASE_BASE=${PDF2MD_RELEASE_BASE:-https://github.com/$REPO/releases/download/v$VERSION}
OS=${PDF2MD_OS:-$(uname -s)}
ARCH=${PDF2MD_ARCH:-$(uname -m)}

die() { echo "pdf2md install: $*" >&2; exit 1; }

[ $# -eq 1 ] || die "usage: install.sh <data-dir>"
case "$OS-$ARCH" in
  Linux-x86_64) TARGET=x86_64-unknown-linux-gnu ;;
  *) die "unsupported platform: $OS $ARCH (supported: Linux x86_64, Windows x86_64)" ;;
esac
command -v curl >/dev/null || die "curl is required"
command -v sha256sum >/dev/null || die "sha256sum is required"

BIN=$1/bin
mkdir -p "$BIN"
TMP=$(mktemp -d "$1/.install.XXXXXX")
trap 'rm -rf "$TMP"' EXIT

fetch() { # url out
  curl -fsSL --retry 2 -o "$2" "$1" || die "download failed: $1"
}
verify() { # file expected-sha256
  actual=$(sha256sum "$1" | cut -d' ' -f1)
  [ "$actual" = "$2" ] || die "checksum mismatch for $(basename "$1"): expected $2, got $actual"
}

# 바이너리: 버전이 다르거나 없을 때만 받는다.
if [ "$("$BIN/pdf2md" --version 2>/dev/null || true)" != "pdf2md $VERSION" ]; then
  ARCHIVE=pdf2md-$TARGET.tar.gz
  fetch "$RELEASE_BASE/SHA256SUMS" "$TMP/SHA256SUMS"
  fetch "$RELEASE_BASE/$ARCHIVE" "$TMP/$ARCHIVE"
  expected=$(awk -v f="$ARCHIVE" '$2 == f || $2 == "*" f { print $1 }' "$TMP/SHA256SUMS")
  [ -n "$expected" ] || die "$ARCHIVE is not listed in SHA256SUMS"
  verify "$TMP/$ARCHIVE" "$expected"
  mkdir "$TMP/x"
  tar -xzf "$TMP/$ARCHIVE" -C "$TMP/x"
  [ -f "$TMP/x/pdf2md" ] || die "$ARCHIVE does not contain pdf2md"
  chmod +x "$TMP/x/pdf2md"
  mv -f "$TMP/x/pdf2md" "$BIN/pdf2md"
fi

echo "pdf2md $VERSION ready: $BIN/pdf2md"
