# Holy Crop on iPhone and Android

The phone apps film (or open) a video, find the people in it, follow one of them and keep a vertical
version in the photo library. Everything runs on the phone.

| In the first version | Not yet |
|---|---|
| Live camera, front and back | Batch queue |
| One **Start** button gets the AI model and the camera ready | Online videos and streams |
| Follows automatically; tap a person to choose | OBS and the other live outputs |
| Vertical preview, 9:16, 4:5 or 1:1, with zoom | Your own ONNX models, Red Zone editing |
| Records with sound; saves a vertical copy of an existing video | |
| English and Spanish, upright and sideways | |

## How it is put together

```
crates/holycrop-mobile   the shared engine: a C interface for Swift, a JNI interface for Kotlin
apps/mobile/ios          SwiftUI app (iOS 17+)
apps/mobile/android      Kotlin and Jetpack Compose app (Android 10+, 64-bit ARM)
```

`holycrop-mobile` wraps `holycrop-core`, so detection, tracking, subject lock and the gimbal are the
desktop ones. **Rust decides where to crop; the phone does everything with pixels.** The app hands
the engine a small copy of a picture (640 pixels on the long side, up to 25 times a second) and asks
it for the crop rectangle of every frame it draws. Capture, crop, preview and encoding stay on the
GPU and the hardware encoder: Core Image and AVFoundation on iOS; CameraX, OpenGL ES and MediaCodec
on Android. FFmpeg is not used.

**Why native apps and not Tauri mobile.** The desktop shell sends the preview to a web view as JPEG
and leaves video to FFmpeg. On a phone, camera, preview and recording would have to be native
plugins anyway, and moving pictures through a web view costs battery and smoothness. What is left
is one screen, which is small in SwiftUI and Compose.

Details worth knowing:

* There is one picture, and it is the video being saved. Rings mark the people who can be tapped, green
  for the one being followed; they are not recorded. *See everything* shows the whole camera picture
  with the frame outlined, to pick someone outside it.
* The first launch asks for one tap: it downloads the AI model and starts the camera.
* The model loads into the running session, so following starts while the preview keeps going.
* An upright phone already films 9:16, which leaves no room to pan. Upright pictures therefore start
  at 1.5× zoom; wide pictures start at 1×.
* Taps on an opened video are remembered with their moment and repeated when it is saved.
* iOS uses CoreML. Android runs the model on the CPU: Google has deprecated NNAPI.

## iPhone

Needs a Mac with Xcode, Rust and [XcodeGen](https://github.com/yonaskolb/XcodeGen).

```bash
brew install xcodegen
scripts/build-ios.sh          # simulator build; also creates apps/mobile/ios/HolyCrop.xcodeproj
```

For the simulator:

```bash
xcrun simctl install booted target/ios-app/Build/Products/Debug-iphonesimulator/HolyCrop.app
xcrun simctl launch booted com.holycrop.mobile
```

The simulator has no camera: open a video instead. Drop one on the simulator window to add it to Photos.

On your own iPhone: open `apps/mobile/ios/HolyCrop.xcodeproj`, choose your team under *Signing &
Capabilities*, connect the phone and press Run. A free Apple ID is enough for that (the app then
works for 7 days). TestFlight and the App Store need the paid Apple Developer Program. XcodeGen
rewrites the project from `project.yml`; permanent settings belong there.

## Android

Needs JDK 21, Rust and the Android SDK with NDK `28.2.13676358`. Android Studio installs the SDK, or:

```bash
brew install openjdk@21
rustup target add aarch64-linux-android
export JAVA_HOME=/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home
export ANDROID_HOME=~/Library/Android/sdk
sdkmanager "platform-tools" "platforms;android-37.1" "ndk;28.2.13676358"
```

Then:

```bash
cd apps/mobile/android
./gradlew assembleDebug       # app/build/outputs/apk/debug/app-debug.apk
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

Gradle compiles the Rust engine through `scripts/build-mobile-rust.sh`. The debug build installs on
any phone with USB debugging on. The emulator can play a file as its camera, which is the easiest
way to test live following (use an ARM image on Apple Silicon):

```bash
emulator -avd <name> -camera-back videofile:/path/to/people.mp4
```

`./gradlew assembleRelease` makes an unsigned release build. Publishing needs your own signing key
and a Google Play developer account.

## Tests

`cargo test -p holycrop-mobile` covers loading a model mid-session, tapping, replaying taps in an
export, crop shapes and the C interface. The apps themselves have no automated tests yet.
