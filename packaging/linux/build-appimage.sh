#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
DIST_DIR="$ROOT_DIR/dist/linux"
APPDIR="$DIST_DIR/RustyOBS.AppDir"

cargo build --release -p rustyobs-app --manifest-path "$ROOT_DIR/Cargo.toml"

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"

cp "$ROOT_DIR/target/release/rustyobs" "$APPDIR/usr/bin/rustyobs"
chmod +x "$APPDIR/usr/bin/rustyobs"
cp "$ROOT_DIR/packaging/linux/rustyobs.desktop" "$APPDIR/rustyobs.desktop"
cp "$ROOT_DIR/packaging/linux/rustyobs.desktop" "$APPDIR/usr/share/applications/rustyobs.desktop"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/rustyobs" "$@"
EOF
chmod +x "$APPDIR/AppRun"

tar -C "$DIST_DIR" -czf "$DIST_DIR/RustyOBS-linux-x86_64.tar.gz" "RustyOBS.AppDir"
echo "Linux package ready: $DIST_DIR/RustyOBS-linux-x86_64.tar.gz"
