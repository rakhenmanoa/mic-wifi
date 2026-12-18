#!/usr/bin/env bash
# Compile mic-wifi pour Android (APK debug par défaut).
#
# Prérequis :
#   - Qt 6.12 pour Android (ex. ~/Qt/6.12.1/android_arm64_v8a)
#   - Qt 6.12 hôte de même version (ex. ~/Qt/6.12.1/gcc_64)
#   - Android SDK + NDK r30, JDK 21, CMake, Ninja
#   - rustup target add aarch64-linux-android
#
# Variables :
#   QT_ANDROID_PATH  dossier Qt pour Android (obligatoire)
#   QT_HOST_PATH     dossier Qt hôte (obligatoire)
#   ANDROID_SDK_ROOT / ANDROID_HOME
#   ANDROID_NDK_ROOT / ANDROID_NDK_HOME
#   QT_ANDROID_ABIS  défaut : arm64-v8a
#   BUILD_DIR        défaut : <racine>/build-android
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

: "${QT_ANDROID_PATH:?Définir QT_ANDROID_PATH (ex. \$HOME/Qt/6.12.1/android_arm64_v8a)}"
: "${QT_HOST_PATH:?Définir QT_HOST_PATH (ex. \$HOME/Qt/6.12.1/gcc_64)}"
ANDROID_SDK_ROOT="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-}}"
ANDROID_NDK_ROOT="${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-}}"
: "${ANDROID_SDK_ROOT:?Définir ANDROID_SDK_ROOT ou ANDROID_HOME}"
: "${ANDROID_NDK_ROOT:?Définir ANDROID_NDK_ROOT ou ANDROID_NDK_HOME}"

TOOLCHAIN="$QT_ANDROID_PATH/lib/cmake/Qt6/qt.toolchain.cmake"
if [ ! -f "$TOOLCHAIN" ]; then
    echo "Toolchain Qt Android introuvable : $TOOLCHAIN" >&2
    exit 1
fi

BUILD_DIR="${BUILD_DIR:-$ROOT/build-android}"

# Lie libopus statiquement : sur Android il n'y a pas de libopus système et
# la bibliothèque statique est intégrée à la staticlib Rust.
export OPUS_STATIC=1
export LIBOPUS_STATIC=1

cmake -S "$ROOT/android" -B "$BUILD_DIR" -G Ninja \
    -DCMAKE_TOOLCHAIN_FILE="$TOOLCHAIN" \
    -DQT_HOST_PATH="$QT_HOST_PATH" \
    -DANDROID_SDK_ROOT="$ANDROID_SDK_ROOT" \
    -DANDROID_NDK_ROOT="$ANDROID_NDK_ROOT" \
    -DQT_ANDROID_ABIS="${QT_ANDROID_ABIS:-arm64-v8a}" \
    -DCMAKE_BUILD_TYPE=Release

cmake --build "$BUILD_DIR" --target apk

echo "APK généré dans $BUILD_DIR/android-build/"
