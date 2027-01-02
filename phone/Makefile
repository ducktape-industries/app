# The phone builds (wasm-mobile SPEC §11.2). `crates/phone` is built for
# the phone's target, never with `--workspace`, and as the static library the
# iOS app takes.
#
#   make ios-sim            the simulator app (on a Mac)
#   make ios-check          the Swift type-checked alone against Phone.h: the app and its extensions (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-store-test     the device key store run against a Keychain its test plays (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-wake-test      the faces, pictures and network logos a notice hands to iOS (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-pages-test     what WebKit is answered for a network's page and for a file it frames (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-asks-test      whom a page's yes to the camera or the microphone is for, and when it ends (on a Mac; no Rust, no XcodeGen, no simulator)
#   make ios-archive        the App Store archive, ad-hoc signed with its entitlements (on a Mac); BUILD=<n> is its CFBundleVersion
#
# FEATURES names more of the crate's cargo features; none by default. The AX
# door is in every build and opens on 127.0.0.1:7777 while Debug mode is on.

ROOT := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))/..)
export CARGO_TARGET_DIR ?= $(ROOT)/target
FEATURES ?=
CARGO_FEATURES := $(if $(FEATURES),--features $(FEATURES))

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

.PHONY: ios-sim ios-check ios-store-test ios-wake-test ios-pages-test ios-asks-test ios-widget-test ios-archive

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
		DeviceKeyStore.swift Lock.swift PageAsks.swift Pages.swift PersonKeys.swift Pictured.swift WakeStore.swift Woken.swift \
		Wake/Message.swift Widgets/PressIntent.swift
	cd $(ROOT)/phone/ios && $(call IOS_CHECK,15.0) \
		-import-objc-header Wake/Wake.h -parse-as-library Wake/*.swift Pictured.swift WakeStore.swift Woken.swift
	cd $(ROOT)/phone/ios && $(call IOS_CHECK,16.2) \
		-import-objc-header Widgets/Widgets.h -parse-as-library Widgets/*.swift CardAttributes.swift Pictured.swift WakeStore.swift

ios-store-test:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && xcrun --sdk macosx swiftc -swift-version 5 -module-cache-path $(IOS_OUT)/modules -o $(IOS_OUT)/device-key-store-test \
		DeviceKeyStore.swift WakeStore.swift DeviceKeyStoreTest/main.swift
	$(IOS_OUT)/device-key-store-test

# UIKit and the app's Swift on the Mac itself, as Mac Catalyst has them. Its caches are the build's: a compute run
# writes nowhere else.
CATALYST = sdk="$$(xcrun --sdk macosx --show-sdk-path)" && \
	xcrun --sdk macosx swiftc -swift-version 5 -target arm64-apple-ios17.0-macabi -module-cache-path $(IOS_OUT)/modules \
	-Fsystem "$$sdk/System/iOSSupport/System/Library/Frameworks" -I "$$sdk/System/iOSSupport/usr/lib/swift" \
	-L "$$sdk/System/iOSSupport/usr/lib/swift"

ios-wake-test:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && $(CATALYST) -o $(IOS_OUT)/wake-test \
		Wake/Message.swift Pictured.swift Woken.swift WakeTest/main.swift
	CFFIXED_USER_HOME=$(IOS_OUT)/home $(IOS_OUT)/wake-test

ios-pages-test:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && xcrun --sdk macosx swiftc -swift-version 5 -module-cache-path $(IOS_OUT)/modules -o $(IOS_OUT)/pages-test \
		Pages.swift PagesTest/main.swift
	$(IOS_OUT)/pages-test

ios-asks-test:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && $(CATALYST) -o $(IOS_OUT)/asks-test \
		PageAsks.swift PageAsksTest/main.swift
	$(IOS_OUT)/asks-test

ios-widget-test:
	mkdir -p $(IOS_OUT)
	cd $(ROOT)/phone/ios && xcrun --sdk macosx swiftc -swift-version 5 -module-cache-path $(IOS_OUT)/modules -o $(IOS_OUT)/widget-test \
		Widgets/Moment.swift WidgetTest/main.swift
	$(IOS_OUT)/widget-test

# What ships to TestFlight (release-phone.toml's archive job): the phone's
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
