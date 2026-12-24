#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PYTHON="${PYTHON:-python3}"
VENV_PYTHON="$ROOT/.venv/bin/python"
if [[ ! -x "$VENV_PYTHON" ]]; then
    "$PYTHON" -m venv .venv
fi

"$VENV_PYTHON" -m pip install --upgrade pip
"$VENV_PYTHON" -m pip install -r requirements.txt "pyinstaller>=6.15,<7"
"$VENV_PYTHON" -m unittest discover -s tests
cargo test --locked
cargo build --release --locked

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$VERSION" ]]; then
    echo "Could not read the Pitoceli version from Cargo.toml." >&2
    exit 1
fi

PYINSTALLER_DIST="$ROOT/dist/linux/pyinstaller"
PACKAGE_ROOT="$ROOT/dist/linux/Pitoceli"
DEB_ROOT="$ROOT/dist/linux/deb"
INSTALLER_DIR="$ROOT/dist/installer"
rm -rf "$PYINSTALLER_DIST/pitoceli-worker" "$PACKAGE_ROOT" "$DEB_ROOT"
mkdir -p "$PACKAGE_ROOT/pitoceli-worker" "$DEB_ROOT/DEBIAN" \
    "$DEB_ROOT/opt/pitoceli/pitoceli-worker" "$DEB_ROOT/usr/bin" \
    "$DEB_ROOT/usr/share/applications" "$INSTALLER_DIR"

"$VENV_PYTHON" -m PyInstaller --noconfirm --clean --onedir \
    --name pitoceli-worker \
    --distpath "$PYINSTALLER_DIST" \
    --workpath "$ROOT/target/pyinstaller-linux" \
    --specpath "$ROOT/target/pyinstaller-linux" \
    --collect-all pip python/worker.py

cp "$ROOT/target/release/pitoceli" "$PACKAGE_ROOT/pitoceli"
cp -a "$PYINSTALLER_DIST/pitoceli-worker/." "$PACKAGE_ROOT/pitoceli-worker/"
chmod +x "$PACKAGE_ROOT/pitoceli" "$PACKAGE_ROOT/pitoceli-worker/pitoceli-worker"
cp packaging/linux/run-pitoceli.sh "$PACKAGE_ROOT/run-pitoceli.sh"
chmod +x "$PACKAGE_ROOT/run-pitoceli.sh"

"$VENV_PYTHON" tests/test_packaged_worker.py \
    "$PACKAGE_ROOT/pitoceli-worker/pitoceli-worker"

cp "$PACKAGE_ROOT/pitoceli" "$DEB_ROOT/opt/pitoceli/pitoceli"
cp -a "$PACKAGE_ROOT/pitoceli-worker/." "$DEB_ROOT/opt/pitoceli/pitoceli-worker/"
cp packaging/linux/pitoceli-launcher "$DEB_ROOT/usr/bin/pitoceli"
cp packaging/linux/pitoceli.desktop "$DEB_ROOT/usr/share/applications/pitoceli.desktop"
chmod +x "$DEB_ROOT/opt/pitoceli/pitoceli" \
    "$DEB_ROOT/opt/pitoceli/pitoceli-worker/pitoceli-worker" \
    "$DEB_ROOT/usr/bin/pitoceli"
sed "s/@VERSION@/$VERSION/" packaging/linux/control > "$DEB_ROOT/DEBIAN/control"

DEB_FILE="$INSTALLER_DIR/Pitoceli-Linux-x86_64-$VERSION.deb"
ARCHIVE_FILE="$INSTALLER_DIR/Pitoceli-Linux-x86_64-$VERSION.tar.gz"
dpkg-deb --build --root-owner-group "$DEB_ROOT" "$DEB_FILE"
tar -czf "$ARCHIVE_FILE" -C "$ROOT/dist/linux" Pitoceli

echo "Linux packages created:"
echo "  $DEB_FILE"
echo "  $ARCHIVE_FILE"
