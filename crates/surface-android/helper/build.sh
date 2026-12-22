#!/bin/sh
# Builds ../src/helper.dex from Helper.java. Only needed after a change to it.
# JAVA_HOME: a JDK. ANDROID_JAR: Android's whole framework as classes, such as
# Robolectric's android-all, as android.jar leaves ActivityThread out.
# R8_JAR: Google's R8, which is lib/r8.jar in Android's command-line tools.
set -eu
cd "$(dirname "$0")"
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
"$JAVA_HOME/bin/javac" -nowarn --release 8 -cp "$ANDROID_JAR" -d "$out" surface/Helper.java
"$JAVA_HOME/bin/java" -cp "$R8_JAR" com.android.tools.r8.D8 --release --min-api 26 \
  --lib "$ANDROID_JAR" --output "$out" "$out"/surface/*.class
cp "$out/classes.dex" ../src/helper.dex