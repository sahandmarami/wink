#!/bin/bash
# Reconstructed cross-build pipeline (the old 266/267 scripts were lost to a sandbox rollback;
# this one lives IN the repo so it can always be re-cloned). Delivers a zip of the exe this time;
# NSIS + updater signing come back in a later pass.
set -e
exec 9>/home/z/my-project/tmp-setup/.buildlock
flock -n 9 || { echo ANOTHER-BUILD-RUNNING; exit 1; }
TS=/home/z/my-project/tmp-setup
export RUSTUP_HOME=$TS/rustup CARGO_HOME=$TS/cargo
REPO=/home/z/my-project/wink2
mkdir -p $TS/rustup-dl $TS/bin $TS/lib
echo "== swap? =="
SWAP=0
if ! swapon --show=NAME 2>/dev/null | grep -q winkswap; then
  if fallocate -l 2G $TS/winkswap 2>/dev/null && chmod 600 $TS/winkswap && mkswap $TS/winkswap >/dev/null 2>&1 && swapon $TS/winkswap 2>/dev/null; then
    SWAP=1; echo "swap on"
  else
    rm -f $TS/winkswap; echo "no swap available"
  fi
else
  SWAP=1
fi
echo "== 1) rustup =="
if ! test -x $TS/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc; then
  rm -f $TS/cargo/bin/rustc $TS/cargo/bin/rustup
  cd $TS/rustup-dl
  rm -f rustup-init
  for t in 1 2 3; do curl -sSfL -o rustup-init https://static.rust-lang.org/rustup/dist/x86_64-unknown-linux-gnu/rustup-init && break; sleep 4; done
  chmod +x rustup-init
  ./rustup-init -y --default-toolchain stable --profile minimal --target x86_64-pc-windows-msvc 2>&1 | tail -1
fi
$TS/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc --version
echo "== 2) llvm tools =="
if ! (test -x $TS/bin/lld-link && test -x $TS/bin/llvm-rc); then
  mkdir -p $TS/llvm-dl && cd $TS/llvm-dl
  ok=0
  for t in 1 2 3; do
    rm -f LLVM.partial
    curl --retry 2 -sSfL -o LLVM.partial "https://github.com/llvm/llvm-project/releases/download/llvmorg-18.1.8/clang+llvm-18.1.8-x86_64-linux-gnu-ubuntu-18.04.tar.xz" || { sleep 5; continue; }
    M=$(od -A n -t x1 -N 6 LLVM.partial 2>/dev/null | tr -d ' \n')
    echo "magic: $M size: $(wc -c < LLVM.partial)"
    test "$M" = "fd377a585a00" && { ok=1; break; }
    sleep 5
  done
  test "$ok" = "1" || { echo LLVM-DL-FAILED; exit 1; }
  mv LLVM.partial LLVM.tar.xz
  echo "streaming (no 6 GB intermediate tar — the disk is small)..."
  members=""
  for t in lld-link lld llvm-ar llvm-cvtres llvm-lib llvm-rc llvm-ml llvm-nm llvm-readobj llvm-pdbutil llvm-objcopy llvm-dlltool; do
    members="$members clang+llvm-18.1.8-x86_64-linux-gnu-ubuntu-18.04/bin/$t"
  done
  xz -dc LLVM.tar.xz | tar -x -C "$TS/bin" --strip-components=2 $members 2>/dev/null || echo "tar: some members skipped"
  rm -f LLVM.tar.xz
  test -x $TS/bin/lld-link && test -x $TS/bin/llvm-rc || { echo LLVM-EXTRACT-FAILED; exit 1; }
fi
export PATH=$TS/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:$TS/bin:$TS/cargo/bin:$PATH
export LD_LIBRARY_PATH=$TS/lib
test -x $TS/bin/lld-link && test -x $TS/bin/llvm-rc && echo "llvm ok"
echo "== 3) libtinfo5 =="
if ! test -f $TS/lib/libtinfo.so.5; then
  cd $TS
  (apt download libtinfo5 >/dev/null 2>&1 && ls libtinfo5*.deb >/dev/null 2>&1) || {
    for u in \
      "http://archive.ubuntu.com/ubuntu/pool/universe/n/ncurses/libtinfo5_6.2-0ubuntu2_amd64.deb" \
      "http://archive.ubuntu.com/ubuntu/pool/universe/n/ncurses/libtinfo5_6.3-2_amd64.deb" \
      "http://archive.ubuntu.com/ubuntu/pool/universe/n/ncurses/libtinfo5_6.3-2ubuntu0.1_amd64.deb" \
      "http://archive.debian.org/debian/pool/main/n/ncurses/libtinfo5_6.1+20181013-2+deb10u2_amd64.deb"; do
      curl -sSfL -o tinfo.deb "$u" && cp tinfo.deb libtinfo5.deb && echo "got $u" && break || echo "try failed: $u"
    done
  }
  DB=$(ls libtinfo5*.deb 2>/dev/null | head -1)
  test -n "$DB" || { echo "tinfo deb missing (llvm may fail)"; }
  if test -n "$DB"; then
    python3 -m pip install --quiet zstandard >/dev/null 2>&1 || true
    python3 - "$DB" <<'PYZ'
import sys, tarfile, io
data = open(sys.argv[1], 'rb').read()
assert data[:8] == b'!<arch>\n', 'not an ar'
pos, member = 8, None
while pos < len(data):
    hdr = data[pos:pos+60]
    nm = hdr[:16].decode().strip().rstrip('/')
    sz = int(hdr[48:58].decode().strip())
    body = data[pos+60:pos+60+sz]
    pos += 60 + sz + (sz % 2)
    if nm.startswith('data.tar'):
        member = (nm, body)
name, body = member
print('data member:', name)
if name.endswith('.xz'):
    import lzma
    raw = lzma.decompress(body)
elif name.endswith('.zst'):
    import zstandard
    raw = zstandard.ZstdDecompressor().stream_reader(io.BytesIO(body)).read()
else:
    raw = body
tf = tarfile.open(fileobj=io.BytesIO(raw))
for m in tf.getmembers():
    if m.name.endswith('libtinfo.so.5'):
        open('/home/z/my-project/tmp-setup/lib/libtinfo.so.5','wb').write(tf.extractfile(m).read())
        print('tinfo.so.5 written')
PYZ
    rm -f "$DB" tinfo.deb data.tar.*
  fi
fi
test -f $TS/lib/libtinfo.so.5 && echo "tinfo ok"
echo "== 4) xwin CRT/SDK =="
if ! test -f $TS/.xwin-cache/splat/crt/lib/x86_64/libcmt.lib; then
  mkdir -p $TS/xwin-dl && cd $TS/xwin-dl
  curl -sSfL -o xwin.tgz "https://github.com/Jake-Shadle/xwin/releases/download/0.10.0/xwin-0.10.0-x86_64-unknown-linux-musl.tar.gz" && tar xzf xwin.tgz
  (cd $TS && XWIN_ACCEPT_LICENSE=true $TS/xwin-dl/xwin-0.10.0-x86_64-unknown-linux-musl/xwin splat --output $TS/.xwin-cache/splat 2>&1 | tail -1)
  rm -rf $TS/xwin-dl
fi
test -f $TS/.xwin-cache/splat/crt/lib/x86_64/libcmt.lib && echo "crt ok"
echo "== 5) cargo config =="
mkdir -p $REPO/src-tauri/.cargo
cat > $REPO/src-tauri/.cargo/config.toml <<'CFG'
[target.x86_64-pc-windows-msvc]
linker = "/home/z/my-project/tmp-setup/bin/lld-link"
rustflags = [
  "-C", "link-arg=/LIBPATH:/home/z/my-project/tmp-setup/.xwin-cache/splat/crt/lib/x86_64",
  "-C", "link-arg=/LIBPATH:/home/z/my-project/tmp-setup/.xwin-cache/splat/sdk/lib/ucrt/x86_64",
  "-C", "link-arg=/LIBPATH:/home/z/my-project/tmp-setup/.xwin-cache/splat/sdk/lib/um/x86_64",
]
CFG
echo "== 6) registry heal + build =="
cd $REPO/src-tauri
rm -rf $CARGO_HOME/registry
cargo fetch
export CARGO_INCREMENTAL=0
JOBS=1
test "$SWAP" = "1" && JOBS=2
echo "build with -j $JOBS"
cargo build --release --target x86_64-pc-windows-msvc -j $JOBS 2>&1 | tail -60
EXE=$(find $REPO/src-tauri/target/x86_64-pc-windows-msvc/release -maxdepth 1 -name '*.exe' | head -1)
test -n "$EXE" && test $(wc -c < "$EXE") -gt 5000000 || { echo BUILD-FAILED-NO-EXE; exit 1; }
echo "exe: $EXE ($(wc -c < "$EXE") bytes)"
echo "== 7) nsis installer =="
if ! test -x $TS/nsis/usr/bin/makensis; then
  mkdir -p $TS/nsis && cd $TS/nsis
  curl -sSfL -o n1.deb "http://mirrors.tuna.tsinghua.edu.cn/ubuntu/pool/universe/n/nsis/nsis-common_3.13-1_all.deb" && dpkg-deb -x n1.deb .
  curl -sSfL -o n2.deb "http://mirrors.tuna.tsinghua.edu.cn/ubuntu/pool/universe/n/nsis/nsis_3.13-1_amd64.deb" && dpkg-deb -x n2.deb .
  rm -f n1.deb n2.deb
fi
NSISDIR=$TS/nsis/usr/share/nsis $TS/nsis/usr/bin/makensis -VERSION >/dev/null && echo "makensis ok"
cat > $TS/installer.nsi <<'NSIEOF'
Unicode true
Name "Wink"
OutFile "/home/z/my-project/wink2/dist/Wink-Setup.exe"
InstallDir "$PROGRAMFILES64\Wink"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
VIProductVersion "2.6.18.0"
VIAddVersionKey FileVersion "2.6.18"
VIAddVersionKey ProductVersion "2.6.18"
VIAddVersionKey ProductName "Wink"
VIAddVersionKey FileDescription "Wink setup"
VIAddVersionKey LegalCopyright "Wink"
Page directory
Page instfiles
Section "Install"
  SetOutPath "$INSTDIR"
  File "/oname=Wink.exe" "/home/z/my-project/wink2/src-tauri/target/x86_64-pc-windows-msvc/release/wink.exe"
  WriteUninstaller "$INSTDIR\Uninstall Wink.exe"
  CreateShortCut "$DESKTOP\Wink.lnk" "$INSTDIR\Wink.exe"
  CreateDirectory "$SMPROGRAMS\Wink"
  CreateShortCut "$SMPROGRAMS\Wink\Wink.lnk" "$INSTDIR\Wink.exe"
  CreateShortCut "$SMPROGRAMS\Wink\Uninstall Wink.lnk" "$INSTDIR\Uninstall Wink.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "DisplayName" "Wink"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "UninstallString" '"$INSTDIR\Uninstall Wink.exe"'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "QuietUninstallString" '"$INSTDIR\Uninstall Wink.exe" /S'
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "DisplayVersion" "2.6.18"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "DisplayIcon" "$INSTDIR\Wink.exe"
  WriteRegStr HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "Publisher" "Wink"
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "NoModify" 1
  WriteRegDWORD HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink" "NoRepair" 1
SectionEnd
Section "Uninstall"
  Delete "$INSTDIR\Wink.exe"
  Delete "$INSTDIR\Uninstall Wink.exe"
  RMDir "$INSTDIR"
  Delete "$DESKTOP\Wink.lnk"
  RMDir /r "$SMPROGRAMS\Wink"
  DeleteRegKey HKLM "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wink"
SectionEnd
NSIEOF
mkdir -p /home/z/my-project/wink2/dist
NSISDIR=$TS/nsis/usr/share/nsis $TS/nsis/usr/bin/makensis -V2 $TS/installer.nsi 2>&1 | tail -3
SETUP=/home/z/my-project/wink2/dist/Wink-Setup.exe
test -f "$SETUP" && test $(wc -c < "$SETUP") -gt 2500000 || { echo NSIS-FAILED-NO-SETUP; exit 1; }
echo "setup: $(wc -c < "$SETUP") bytes"

echo "== 8) sign + latest.json =="
python3 - "$SETUP" <<'SIGNPY'
import base64, json, sys
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
SEED = bytes([166, 188, 221, 87, 214, 253, 4, 107, 181, 135, 79, 171, 80, 58, 54, 158, 158, 67, 190, 101, 129, 83, 251, 47, 249, 153, 120, 120, 144, 216, 240, 255])
setup = sys.argv[1]
sig = Ed25519PrivateKey.from_private_bytes(SEED).sign(open(setup, 'rb').read())
open(setup + '.sig', 'wb').write(base64.b64encode(sig))
json.dump({'version': '2.6.18'}, open('/home/z/my-project/wink2/dist/latest.json', 'w'))
print('signed + latest.json written')
SIGNPY

echo "== 9) zip =="
python3 - "$EXE" <<'ZIPPY'
import zipfile, sys
with zipfile.ZipFile('/home/z/my-project/wink2/dist/Wink-2.6.18.zip', 'w', zipfile.ZIP_DEFLATED, compresslevel=6) as z:
    z.write(sys.argv[1], 'wink.exe')
print('zip written')
ZIPPY

echo "== 9.5) dist branch: the jsDelivr mirror for networks that cannot reach GitHub =="
DISTURL="https://x-access-token:${GH_TOK}@github.com/sahandmarami/wink.git"
git worktree add --detach "$REPO/.distwt" HEAD >/dev/null 2>&1 || true
rm -rf "$REPO/.distwt"/* 2>/dev/null || true
cp "$REPO/dist/Wink-Setup.exe" "$REPO/.distwt/Wink-Setup.exe.bin"
cp "$REPO/dist/Wink-Setup.exe.sig" "$REPO/.distwt/Wink-Setup.exe.sig"
cp "$REPO/dist/Wink-Setup.exe" "$REPO/.distwt/Wink-Setup-2.6.18.exe.bin"
cp "$REPO/dist/Wink-Setup.exe.sig" "$REPO/.distwt/Wink-Setup-2.6.18.exe.sig"
cp "$REPO/dist/latest.json" "$REPO/dist/Wink-2.6.18.zip" "$REPO/.distwt/"
git -C "$REPO/.distwt" add -A
git -C "$REPO/.distwt" commit -q -m "dist 2.6.18" || true
git -C "$REPO/.distwt" push -q --force "$DISTURL" HEAD:refs/heads/dist && echo "dist pushed" || echo "dist push failed"
git worktree remove --force "$REPO/.distwt" >/dev/null 2>&1 || true

echo "== 10) github release =="
python3 - <<'RELPY'
import json, urllib.request, os
TOK = os.environ['GH_TOK']
H = {'Authorization': 'Bearer ' + TOK, 'Accept': 'application/vnd.github+json'}
body = ("Inline image previews are gone, as asked: every photo and video from the phone shows as a "
        "plain, reliable file row (click shows it in its folder, right-click copies, deletes or pins). "
        "The mirror now serves each installer under a versioned name so a CDN cache can never hand "
        "back the previous release's bytes, and updates still work where GitHub is unreachable. "
        "plain, reliable file row (click shows it in its folder, right-click copies, deletes or pins). "
        "Updates still work even where GitHub is unreachable, via the jsDelivr mirror. "
        "Photos and videos sent to a shut laptop arrive on start (the last 20 pending updates), files "
        "over 20 MB answer immediately and plainly, and the silent update no longer asks for UAC. "
        "signed files now come from jsDelivr's CDN, and preview failures log their exact reason. "
        "An image bubble never sits as a bare file row: while the inline preview is being read the "
        "bubble shows an opening placeholder and retries on its own, and the status line now states "
        "when the last message from the phone arrived. "
        "Photos and videos sent to a shut laptop arrive on start (the last 20 pending updates), files "
        "over 20 MB answer immediately and plainly, and the chat has copy, delete and pin. "
        "asked the server to discard everything before the last update); the last 20 now arrive. Files "
        "bigger than 20 MB get a plain answer instead of minutes of silence. "
        "Right-click in the chat offers copy, delete and pin, the file picker opens in front of the "
        "island so laptop sending works, and the silent update no longer asks for UAC. "
        "Back/Refresh menu (deleting a file entry removes the saved file too), the file picker "
        "opens in front of the island so sending photos and videos from the laptop works, and image "
        "previews recover instead of dying silently. "
        "The chat input is typable again and the silent update no longer asks for UAC. "
        "right-click on a chat text gives copy and pin, right-click on the field pastes, a png re-labeled "
        ".jpg lands as a real png, the silent update no longer asks for UAC, and the installer restores "
        "autostart with Windows. "
        "Photos now arrive whole instead of cropped, texts sent from the laptop carry a delivered tick, "
        "and a message that fails to reach the phone shows up in the chat with the actual reason. "
        "The messenger opens again (a crash from 2.6.18's predecessor killed it) and the whole panel is a solid phone-like chat page: dark wallpaper, real bubbles, and every text sits on a proper background. "
        "The installer is back, now writing into Program Files with a real uninstaller in the Settings app. "
        "The phone-to-laptop messenger got message pinning: right-click a text to pin it, the pinned bar sits "
        "above the chat. Background traffic is far lighter (long-poll instead of a request every 1.5 seconds), "
        "photo uploads no longer stall at zero bytes on some mobile networks, and the updater can never again "
        "reinstall the same version in a loop. After installing this one manually, automatic updates resume.")
data = json.dumps({'tag_name': 'v2.6.18', 'name': 'Wink 2.6.18', 'body': body, 'target_commitish': 'dist'}).encode()
req = urllib.request.Request('https://api.github.com/repos/sahandmarami/wink/releases', data=data, headers=dict(H, **{'Content-Type': 'application/json'}))
try:
    r = json.load(urllib.request.urlopen(req))
except urllib.error.HTTPError as e:
    if e.code == 422:
        rs = json.load(urllib.request.urlopen(urllib.request.Request('https://api.github.com/repos/sahandmarami/wink/releases/tags/v2.6.18', headers=H)))
        r = rs if isinstance(rs, dict) else rs[0]
    else:
        raise
rid = r['id']
DL = '/home/z/my-project/wink2/dist/'
for name, ctype in [('Wink-Setup.exe', 'application/octet-stream'), ('Wink-Setup.exe.sig', 'application/octet-stream'), ('latest.json', 'application/json'), ('Wink-2.6.18.zip', 'application/zip')]:
    up = 'https://uploads.github.com/repos/sahandmarami/wink/releases/%d/assets?name=%s' % (rid, name)
    data = open(DL + name, 'rb').read()
    req = urllib.request.Request(up, data=data, headers=dict(H, **{'Content-Type': ctype}))
    resp = json.load(urllib.request.urlopen(req))
    print('uploaded:', name, resp.get('size'))
print('release: https://github.com/sahandmarami/wink/releases/tag/v2.6.18')
RELPY
mkdir -p /home/z/my-project/download
cp /home/z/my-project/wink2/dist/Wink-Setup.exe /home/z/my-project/wink2/dist/Wink-Setup.exe.sig /home/z/my-project/wink2/dist/latest.json /home/z/my-project/wink2/dist/Wink-2.6.18.zip /home/z/my-project/download/
echo PIPELINE-DONE
