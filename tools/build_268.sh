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
$TS/cargo/bin/rustc --version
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
  echo "decompressing..."
  xz -dc LLVM.tar.xz > LLVM.plain.tar
  for t in lld-link lld llvm-ar llvm-cvtres llvm-lib llvm-rc llvm-ml llvm-nm llvm-readobj llvm-pdbutil llvm-objcopy llvm-dlltool; do
    tar -xf LLVM.plain.tar -C "$TS/bin" --strip-components=2 "clang+llvm-18.1.8-x86_64-linux-gnu-ubuntu-18.04/bin/$t" 2>/dev/null || echo "tar: $t missing"
  done
  rm -f LLVM.tar.xz LLVM.plain.tar
  test -x $TS/bin/lld-link && test -x $TS/bin/llvm-rc || { echo LLVM-EXTRACT-FAILED; exit 1; }
fi
export PATH=$TS/bin:$TS/cargo/bin:$PATH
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
if test -f $TS/lib/libtinfo.so.5; then
  llvm-rc --version >/dev/null 2>&1 && echo "tinfo ok (llvm-rc runs)" || { echo "tinfo unusable, removing"; rm -f $TS/lib/libtinfo.so.5; }
fi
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
test -n "$EXE" && test $(wc -c < "$EXE") -gt 8000000 || { echo BUILD-FAILED-NO-EXE; exit 1; }
echo "exe: $EXE ($(wc -c < "$EXE") bytes)"
echo "== 7) zip =="
python3 - "$EXE" <<'PY'
import zipfile, sys
src = sys.argv[1]
out = '/home/z/my-project/download/Wink-2.6.8.zip'
with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=6) as z:
    z.write(src, 'wink.exe')
print('zip written', out)
PY
echo "== 8) github release =="
python3 - "$EXE" <<'PY'
import json, urllib.request, os, sys
TOK = os.environ['GH_TOK']
H = {'Authorization': 'Bearer ' + TOK, 'Accept': 'application/vnd.github+json'}
body = ("Sending from the laptop now really works: the file bytes ride on curl stdin so Persian-digit names and "
        "non-ASCII Windows paths cannot break the upload. Pictures from either side show as real inline previews "
        "in the chat, tap one to open it. Failed sends now say why. NOTE: this release is a zip (wink.exe inside) "
        "because the installer pipeline is being rebuilt; auto-update resumes from the next installer release.")
data = json.dumps({'tag_name': 'v2.6.8', 'name': 'Wink 2.6.8', 'body': body}).encode()
req = urllib.request.Request('https://api.github.com/repos/sahandmarami/wink/releases', data=data, headers=dict(H, **{'Content-Type': 'application/json'}))
try:
    r = json.load(urllib.request.urlopen(req))
except urllib.error.HTTPError as e:
    if e.code == 422:  # already exists -> reuse
        rs = json.load(urllib.request.urlopen(urllib.request.Request('https://api.github.com/repos/sahandmarami/wink/releases/tags/v2.6.8', headers=H)))
        r = rs if isinstance(rs, dict) else rs[0]
    else:
        raise
rid = r['id']
up = 'https://uploads.github.com/repos/sahandmarami/wink/releases/%d/assets?name=Wink-2.6.8.zip' % rid
data = open('/home/z/my-project/download/Wink-2.6.8.zip', 'rb').read()
req = urllib.request.Request(up, data=data, headers=dict(H, **{'Content-Type': 'application/zip'}))
resp = json.load(urllib.request.urlopen(req))
print('uploaded:', resp.get('browser_download_url'))
print('release: https://github.com/sahandmarami/wink/releases/tag/v2.6.8')
PY
echo PIPELINE-DONE
