# The phone builds (wasm-mobile SPEC §11.2). `crates/phone` is built per
# phone target, never with `--workspace`, and as the library each launcher
# takes: a shared one for the Android Activity, a static one for the iOS app.
#
#   make android            the APK, x86_64 (the emulator); ANDROID_ABI=arm64-v8a for a phone
#   make android-run        installs it and starts it (adb's one device)
#   make android-check      the Kotlin compile alone (compileDebugKotlin, no Rust, no NDK); GRADLE_FLAGS=--offline as the gate runs it
#   make android-store-test the Kotlin device key store run against a Keystore its test plays (on Linux; java and kotlinc on PATH, TINK=<the tink-android jar>)
#   make ios-sim            the simulator app (on a Mac)
#   make ios-check          the Swift type-checked alone against Phone.h: the app and its extensions (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-store-test     the device key store run against a Keychain its test plays (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-archive        the App Store archive, ad-hoc signed with its entitlements (on a Mac); BUILD=<n> is its CFBundleVersion
#
# FEATURES names more of the crate's cargo features; none by default. The AX
# door is in every build and opens on 127.0.0.1:7777 while Debug mode is on.

ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))/..)
export CARGO_TARGET_DIR ?= $(ROOT)/target
FEATURES ?=
CARGO_FEATURES := $(if $(FEATURES),--features $(FEATURES))

ANDROID_ABI ?= x86_64
ANDROID_TRIPLE_x86_64 := x86_64-linux-android
ANDROID_TRIPLE_arm64-v8a := aarch64-linux-android
ANDROID_OUT := $(ROOT)/phone/android/app/build/rust
APK := $(ROOT)/phone/android/app/build/outputs/apk/debug/app-debug.apk

IOS_OUT := $(ROOT)/phone/ios/build/rust
# rustc's `note: native-static-libs:` line, as the xcconfig the project
# reads. The cargo line asks for plain text (`--color never`): CI sets
# CARGO_TERM_COLOR=always, the coloured note matched nothing, and the app
# linked only what clang and Swift name themselves: no WebKit, which objc2
# looks up at run time, so it crashed at launch. No line stops the build.
LINK_XCCONFIG = libs="$$(sed -n 's/^note: native-static-libs: //p' $(IOS_OUT)/rustc.log | tail -1)"; \
	[ -n "$$libs" ] || { echo "no native-static-libs line in $(IOS_OUT)/rustc.log"; exit 1; }; \
	printf 'RUST_NATIVE_LIBS = %s\n' "$$libs" > $(IOS_OUT)/link.xcconfig
# The Wake and Widgets extensions' own library (`crates/wake-extension`), its frameworks added to the same xcconfig.
WAKE_XCCONFIG = libs="$$(sed -n 's/^note: native-static-libs: //p' $(IOS_OUT)/wake-rustc.log | tail -1)"; \
	[ -n "$$libs" ] || { echo "no native-static-libs line in $(IOS_OUT)/wake-rustc.log"; exit 1; }; \
	printf 'RUST_WAKE_LIBS = %s\n' "$$libs" >> $(IOS_OUT)/link.xcconfig
IOS_APP := $(ROOT)/phone/ios/build/derived/Build/Products/Debug-iphonesimulator/Ducktape.app
IOS_ARCHIVE := $(ROOT)/phone/ios/build/Ducktape.xcarchive
IOS_ARCHIVED_APP := $(IOS_ARCHIVE)/Products/Applications/Ducktape.app
include $(ROOT)/publisher.env
BUILD ?= 1

IOS_SIM_PLATFORM = $$(xcrun --sdk iphonesimulator --show-sdk-platform-path)

.PHONY: android android-run android-check android-store-test ios-sim ios-check ios-store-test ios-archive

android:
	cd $(ROOT) && cargo ndk -t $(ANDROID_ABI) -P 26 rustc -p ducktape-phone --lib --profile phone $(CARGO_FEATURES) --crate-type cdylib
	mkdir -p $(ANDROID_OUT)/jniLibs/$(ANDROID_ABI) $(ANDROID_OUT)/assets/fonts
	cp $(CARGO_TARGET_DIR)/$(ANDROID_TRIPLE_$(ANDROID_ABI))/phone/libducktape_phone.so $(ANDROID_OUT)/jniLibs/$(ANDROID_ABI)/
	# gm reads the colour emoji face from the APK's assets
	cp $(ROOT)/assets/fonts/NotoColorEmoji.ttf $(ANDROID_OUT)/assets/fonts/
	# the quack every notice plays (Ring.kt)
	mkdir -p $(ANDROID_OUT)/res/raw
	cp $(ROOT)/assets/sounds/quack.wav $(ANDROID_OUT)/res/raw/
	cd $(ROOT)/phone/android && ./gradlew --quiet assembleDebug

android-check:
	cd $(ROOT)/phone/android && ./gradlew --quiet $(GRADLE_FLAGS) :app:compileDebugKotlin

ANDROID_STORE_TEST := $(ANDROID_OUT)/store-test
android-store-test:
	mkdir -p $(ANDROID_STORE_TEST)
	echo 'void Java_industries_ducktape_devicekey_DeviceKeyStore_attach(void *env, void *store) {}' \
		| cc -shared -fPIC -o $(ANDROID_STORE_TEST)/libducktape_phone.so -x c -
	cd $(ROOT)/phone/android && kotlinc -include-runtime -classpath $(TINK) -d $(ANDROID_STORE_TEST)/test.jar \
		app/src/main/java/industries/ducktape/devicekey/DeviceKeyStore.kt DeviceKeyStoreTest
	java -Djava.library.path=$(ANDROID_STORE_TEST) -Djava.io.tmpdir=$(ANDROID_STORE_TEST) -classpath $(ANDROID_STORE_TEST)/test.jar:$(TINK) \
		industries.ducktape.devicekey.test.MainKt

android-run: android
	adb install -r $(APK)
	adb shell am force-stop industries.ducktape.mobile
	adb shell am start -n industries.ducktape.mobile/.MainActivity

# The static library, the frameworks rustc says it needs (an xcconfig the
# XcodeGen project reads), the project, the app. On the shared Mac: four jobs.
ios-sim:
	mkdir -p $(IOS_OUT)/iphonesimulator
	cd $(ROOT) && IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo rustc --color never -p ducktape-phone --lib --profile phone \
		--target aarch64-apple-ios-sim $(CARGO_FEATURES) --crate-type staticlib -- --print native-static-libs \
		2> $(IOS_OUT)/rustc.log || { cat $(IOS_OUT)/rustc.log; exit 1; }
	$(LINK_XCCONFIG)
	cd $(ROOT) && IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo rustc --color never -p ducktape-wake-extension --lib --profile phone \
		--target aarch64-apple-ios-sim --crate-type staticlib -- --print native-static-libs \
		2> $(IOS_OUT)/wake-rustc.log || { cat $(IOS_OUT)/wake-rustc.log; exit 1; }
	$(WAKE_XCCONFIG)
	cp $(CARGO_TARGET_DIR)/aarch64-apple-ios-sim/phone/libducktape_phone.a $(IOS_OUT)/iphonesimulator/
	cp $(CARGO_TARGET_DIR)/aarch64-apple-ios-sim/phone/libducktape_wake_extension.a $(IOS_OUT)/iphonesimulator/
	cd $(ROOT)/phone/ios && xcodegen generate --quiet
	cd $(ROOT)/phone/ios && xcodebuild -project Ducktape.xcodeproj -scheme Ducktape -sdk iphonesimulator \
		-configuration Debug -destination 'generic/platform=iOS Simulator' -derivedDataPath build/derived -jobs 4 -quiet build
	@echo $(IOS_APP)

IOS_CHECK = xcrun --sdk iphonesimulator swiftc -typecheck -swift-version 5 -target arm64-apple-ios$(1)-simulator \
	-module-cache-path $(IOS_OUT)/modules

ios-check:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && $(call IOS_CHECK,15.0) \
		-import-objc-header Phone.h App.swift Artifact.swift CardAttributes.swift Cards.swift InlinePages.swift \
		DeviceKeyStore.swift Pictured.swift WakeStore.swift Woken.swift
	cd $(ROOT)/phone/ios && $(call IOS_CHECK,15.0) \
		-parse-as-library AskContent/*.swift
	cd $(ROOT)/phone/ios && $(call IOS_CHECK,15.0) \
		-import-objc-header Wake/Wake.h -parse-as-library Wake/*.swift Pictured.swift WakeStore.swift Woken.swift
	cd $(ROOT)/phone/ios && $(call IOS_CHECK,16.2) \
		-import-objc-header Widgets/Widgets.h -parse-as-library Widgets/*.swift CardAttributes.swift Pictured.swift WakeStore.swift

ios-store-test:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && xcrun --sdk macosx swiftc -swift-version 5 -module-cache-path $(IOS_OUT)/modules -o $(IOS_OUT)/device-key-store-test \
		DeviceKeyStore.swift WakeStore.swift DeviceKeyStoreTest/main.swift
	$(IOS_OUT)/device-key-store-test

# What ships to TestFlight (release-stable.toml's archive job): the phone's
# library on its default features, whatever FEATURES says, archived without a
# signing identity; the workflow signs it on export.
ios-archive:
	mkdir -p $(IOS_OUT)/iphoneos
	cd $(ROOT) && IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo rustc --color never -p ducktape-phone --lib --profile phone \
		--target aarch64-apple-ios --crate-type staticlib -- --print native-static-libs \
		2> $(IOS_OUT)/rustc.log || { cat $(IOS_OUT)/rustc.log; exit 1; }
	$(LINK_XCCONFIG)
	cd $(ROOT) && IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo rustc --color never -p ducktape-wake-extension --lib --profile phone \
		--target aarch64-apple-ios --crate-type staticlib -- --print native-static-libs \
		2> $(IOS_OUT)/wake-rustc.log || { cat $(IOS_OUT)/wake-rustc.log; exit 1; }
	$(WAKE_XCCONFIG)
	cp $(CARGO_TARGET_DIR)/aarch64-apple-ios/phone/libducktape_phone.a $(IOS_OUT)/iphoneos/
	cp $(CARGO_TARGET_DIR)/aarch64-apple-ios/phone/libducktape_wake_extension.a $(IOS_OUT)/iphoneos/
	cd $(ROOT)/phone/ios && xcodegen generate --quiet
	cd $(ROOT)/phone/ios && xcodebuild -project Ducktape.xcodeproj -scheme Ducktape -sdk iphoneos \
		-configuration Release -destination 'generic/platform=iOS' -derivedDataPath build/derived -jobs 4 -quiet \
		archive -archivePath $(IOS_ARCHIVE) CODE_SIGNING_ALLOWED=NO AppIdentifierPrefix=$(APPLE_TEAM). CURRENT_PROJECT_VERSION=$(BUILD)
	for plist in $(IOS_ARCHIVED_APP)/Info.plist $(IOS_ARCHIVED_APP)/PlugIns/Wake.appex/Info.plist \
		$(IOS_ARCHIVED_APP)/PlugIns/Widgets.appex/Info.plist; do \
		group="$$(plutil -extract WakeAccessGroup raw "$$plist")" || exit 1; \
		case "$$group" in $(APPLE_TEAM).*) ;; *) \
			echo "$$plist names the keychain group $$group, which team $(APPLE_TEAM) does not sign for"; exit 1;; \
		esac; \
	done
	# an unsigned archive carries no entitlements, and the export signs the app
	# with those it carries: Push (the ring's PushKit) travels in an ad-hoc
	# signature, which needs no identity; the extensions that read the keychain group, inside the app, are signed first with it
	for name in Wake Widgets; do \
		codesign --force --sign - --timestamp=none --entitlements $(ROOT)/phone/ios/$$name/$$name.entitlements \
			$(IOS_ARCHIVED_APP)/PlugIns/$$name.appex || exit 1; \
	done
	codesign --force --sign - --timestamp=none --entitlements $(ROOT)/phone/ios/Ducktape.entitlements \
		$(IOS_ARCHIVED_APP)
	@echo $(IOS_ARCHIVE)
