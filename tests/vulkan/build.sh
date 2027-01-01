#!/bin/bash
# build.sh <out.apk>: the app that draws with Vulkan. It needs the NDK, for its headers of Vulkan, glslc and libvulkan to link with
# (NDK=path), besides what tests/apk.sh needs: build tools (BT) and android.jar (PF). Unlike the other tests it is a NativeActivity
# without Java, so it does not go through apk.sh.
set -e
D=$(cd "$(dirname "$0")" && pwd); O=$(realpath -m "${1:-$D/../../target/vulkan.apk}"); T=$(mktemp -d)
B=${BT:-${TOOLS:-$HOME/tinydroid-tools}/android-15}; P=${PF:-${TOOLS:-$HOME/tinydroid-tools}/android-11/android.jar}
[ -n "$NDK" ] || { echo "NDK=<path of the Android NDK> is needed"; exit 1; }
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) H=windows-x86_64; X=.exe; S=.bat;; *) H=linux-x86_64; X=; S=;; esac
# paths as the programs of Windows want them
m() { if [ -n "$X" ]; then cygpath -m "$1"; else echo "$1"; fi; }
T=$(m $T); D=$(m "$D"); O=$(m "$O"); NDK=$(m "$NDK")
L=$NDK/toolchains/llvm/prebuilt/$H
# the shaders as SPIR-V, into the library
for s in vert frag comp; do printf 'static const uint32_t %s_spv[] = ' $s; "$NDK/shader-tools/$H/glslc$X" -mfmt=c -o - "$D/jni/triangle.$s"; echo ';'; done > $T/shaders.h
mkdir -p $T/n/lib/arm64-v8a
"$L/bin/clang$X" --target=aarch64-linux-android30 --sysroot="$L/sysroot" -O2 -fPIC -shared -I "$T" -Wl,-soname,libtriangle.so -o $T/n/lib/arm64-v8a/libtriangle.so "$D/jni/triangle.c" -landroid -llog -lvulkan
"$B/aapt2$X" link --debug-mode -o $T/a.apk -I "$P" --manifest "$D/AndroidManifest.xml"
(cd $T/n && "$B/aapt$X" add -0 so $T/a.apk lib/arm64-v8a/libtriangle.so > /dev/null)
"$B/zipalign$X" -f 4 $T/a.apk $T/b.apk
K=${KEY:-${TOOLS:-$HOME/tinydroid-tools}/debug.keystore}; mkdir -p "$(dirname "$K")"; [ -f "$K" ] || keytool -genkeypair -keystore "$K" -storepass android -keypass android -alias k -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Tinydroid Test" > /dev/null 2>&1
"$B/apksigner$S" sign --ks "$K" --ks-pass pass:android --out "$O" $T/b.apk
rm -rf $T; ls -la "$O"
