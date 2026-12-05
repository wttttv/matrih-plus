#!/bin/sh
set -eu
cd "$(dirname "$0")"
./gradlew :app:assembleDebug :app:assembleDebugAndroidTest
cp app/build/outputs/apk/debug/app-debug.apk ../src-tauri/resources/Matrih-Phone.apk
cp app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk ../src-tauri/resources/Matrih-Phone-Agent.apk
