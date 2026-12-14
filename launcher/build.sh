#!/usr/bin/env bash
# Copyright (c) 2026 tearsmilk & TNQKO. All rights reserved. Proprietary — see LICENSE.md.
#
# Собирает systematic-launcher.jar: статический musl-бинарник Systematic, вшитый в тонкий
# java -jar загрузчик (для панелей, запертых на `java -jar server.jar`).
#
# Требует: rustup с таргетом x86_64-unknown-linux-musl (rustup target add x86_64-unknown-linux-musl),
# JDK 17+ (javac/jar). Запускать из любого места — скрипт сам перейдёт в корень репозитория.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
target="x86_64-unknown-linux-musl"

echo "[1/4] Сборка статического бинарника ($target)…"
( cd "$root" && cargo build --release --target "$target" -p systematic-bootstrap )
bin="$root/target/$target/release/systematic"
[ -f "$bin" ] || { echo "нет бинарника $bin"; exit 1; }

echo "[2/4] Вшиваю бинарник в ресурсы загрузчика…"
mkdir -p "$here/src/main/resources/native"
cp "$bin" "$here/src/main/resources/native/systematic"

echo "[3/4] Компиляция загрузчика…"
rm -rf "$here/build"
mkdir -p "$here/build/native"
javac -d "$here/build" "$here/src/main/java/com/systematic/launcher/Launcher.java"
cp "$here/src/main/resources/native/systematic" "$here/build/native/systematic"

echo "[4/4] Сборка jar…"
jar --create --file "$here/systematic-launcher.jar" \
    --main-class com.systematic.launcher.Launcher \
    -C "$here/build" .

size="$(du -h "$here/systematic-launcher.jar" | cut -f1)"
echo "Готово: $here/systematic-launcher.jar ($size)"
echo "Запуск на панели: java -jar systematic-launcher.jar [config.yml]"
