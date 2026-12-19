#!/usr/bin/env bash
# Run from an MSYS2 UCRT64 shell. Keep GTK's bin/lib/share layout relocatable.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ ${MSYSTEM:-} == UCRT64 ]] || { echo "Open an MSYS2 UCRT64 shell first."; exit 1; }
cargo build --release --locked
out=$(mktemp -d target/auxora-windows.XXXXXXXX)
mkdir -p "$out/bin" "$out/share/glib-2.0/schemas"
cp target/release/auxora.exe "$out/bin/"
cp -r assets "$out/bin/"
cp README.md "$out/"
cp "$MINGW_PREFIX/share/glib-2.0/schemas/gschemas.compiled" "$out/share/glib-2.0/schemas/"
cp -r "$MINGW_PREFIX/share/licenses" "$out/share/"
for dir in etc/fonts share/icons/Adwaita share/icons/hicolor lib/gdk-pixbuf-2.0; do
    if [[ -d "$MINGW_PREFIX/$dir" ]]; then
        mkdir -p "$out/$(dirname "$dir")"
        cp -r "$MINGW_PREFIX/$dir" "$out/$dir"
    fi
done

# Follow imports from the executable and image loaders, including indirect DLLs.
queue=("$out/bin/auxora.exe")
while IFS= read -r -d '' module; do queue+=("$module"); done < <(find "$out" -iname '*.dll' -print0)
for ((i=0; i<${#queue[@]}; i++)); do
    imports=$(objdump -p "${queue[i]}" | awk '/DLL Name:/ {print $3}')
    while read -r dll; do
        if [[ -n "$dll" && -f "$MINGW_PREFIX/bin/$dll" && ! -f "$out/bin/$dll" ]]; then
            cp "$MINGW_PREFIX/bin/$dll" "$out/bin/"
            queue+=("$out/bin/$dll")
        fi
    done <<< "$imports"
done
echo "Portable Windows folder: $out"
if [[ -n ${GITHUB_OUTPUT:-} ]]; then echo "folder=$out" >> "$GITHUB_OUTPUT"; fi
