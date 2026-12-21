#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
JDK=${MCSA_JDK_BIN:-/usr/lib/jvm/java-25-openjdk/bin}
mkdir -p dist
BUILD_DIR=$(mktemp -d dist/build.XXXXXX)
trap 'rm -rf -- "$BUILD_DIR"' EXIT
# Используем собственный SDK. Мост TeaVM нужен только при переводе в WebAssembly.
SDK=../plugin-translator/mcsa-bukkit/src/main/java
mapfile -d '' -t sources < <(find "$SDK" -type f -name '*.java' \
  ! -path '*/ru/mcsa/bukkit/Host.java' ! -path '*/ru/mcsa/bukkit/Entry.java' -print0 | LC_ALL=C sort -z)
"$JDK/javac" --release 17 -encoding UTF-8 -proc:none \
  -d "$BUILD_DIR/classes" "${sources[@]}" jvm/ru/mcsa/bukkit/Host.java
"$JDK/javac" --release 17 -encoding UTF-8 -proc:none -Xlint:all -Werror \
  -cp "$BUILD_DIR/classes" -d "$BUILD_DIR/classes" jvm/ru/mcsa/bukkit/*.java \
  src/ru/sheriffanya/launcher/*.java \
  src/pro/gravit/launcher/server/ServerWrapper.java
if [[ -n ${MCSA_BUNDLE_CORE:-} ]]; then
  [[ -f $MCSA_BUNDLE_CORE && -s $MCSA_BUNDLE_CORE && ! -L $MCSA_BUNDLE_CORE ]] || {
    echo 'Укажите полный путь к собранному ядру Linux x86_64 в MCSA_BUNDLE_CORE.' >&2
    exit 1
  }
  mkdir -p "$BUILD_DIR/classes/mcsa"
  cp -- "$MCSA_BUNDLE_CORE" "$BUILD_DIR/classes/mcsa/linux-x64"
  (cd "$BUILD_DIR/classes/mcsa" && sha256sum linux-x64 | cut -d' ' -f1 > linux-x64.sha256)
fi
mkdir -p "$BUILD_DIR/classes/META-INF"
cp -- ../../LICENSE "$BUILD_DIR/classes/META-INF/LICENSE"
"$JDK/jar" --create --file "$BUILD_DIR/server.jar" \
  --main-class ru.sheriffanya.launcher.Launcher -C "$BUILD_DIR/classes" .
mv -- "$BUILD_DIR/server.jar" dist/server.jar
cp -- dist/server.jar dist/ServerWrapper.jar
echo 'Готово: tools/jar-launcher/dist/{server,ServerWrapper}.jar (Java 17+)'
