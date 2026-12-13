APP       := Watcher
VERSION   := 2.0.0
BUILD     := build
BUNDLE    := $(BUILD)/$(APP).app
BINARY    := $(BUNDLE)/Contents/MacOS/$(APP)
PREFIX    ?= /Applications

MIN_MACOS := 26.0
export MACOSX_DEPLOYMENT_TARGET := $(MIN_MACOS)

# Cargo works out what changed; its output is copied into the bundle only when it relinks.
CARGO_BIN := target/release/watcher

ICON      := resources/$(APP).icns
RESOURCES := $(BUNDLE)/Contents/Info.plist $(if $(wildcard $(ICON)),$(BUNDLE)/Contents/Resources/$(APP).icns)

.PHONY: all app run install uninstall snapshot test icon clean FORCE

all: app

app: $(BUILD)/.signed

# Ad-hoc sign only when something in the bundle changed.
$(BUILD)/.signed: $(BINARY) $(RESOURCES)
	@codesign --force --sign - $(BUNDLE)
	@touch $@
	@echo "Built $(BUNDLE) ($$(du -sh $(BUNDLE) | cut -f1))"

$(CARGO_BIN): FORCE
	@cargo build --release --locked

$(BINARY): $(CARGO_BIN)
	@mkdir -p $(@D)
	@cp $< $@

$(BUNDLE)/Contents/Info.plist: resources/Info.plist Makefile
	@mkdir -p $(@D)
	@sed 's/__VERSION__/$(VERSION)/g' $< > $@

$(BUNDLE)/Contents/Resources/$(APP).icns: $(ICON)
	@mkdir -p $(@D)
	@cp $< $@

# Waits for a running copy to quit first: `open` fails while it is still exiting.
STOP      := pkill -x $(APP) && while pgrep -x $(APP) >/dev/null; do sleep 0.1; done; true

run: app
	@$(STOP)
	@open $(BUNDLE)

install: app
	@$(STOP)
	@rm -rf "$(PREFIX)/$(APP).app"
	@cp -R $(BUNDLE) "$(PREFIX)/"
	@open "$(PREFIX)/$(APP).app"
	@echo "Installed to $(PREFIX)/$(APP).app"

uninstall:
	@$(STOP)
	@rm -rf "$(PREFIX)/$(APP).app"

# Renders every popup and the menu bar to docs/ after sampling for SAMPLE seconds.
SAMPLE ?= 3
snapshot: app
	@$(BINARY) --snapshot docs $(SAMPLE)

test:
	@cargo test --locked

icon: tools/icon.rs
	@rm -rf $(BUILD)/icon.iconset && mkdir -p $(BUILD)/icon.iconset
	@cargo run --release --locked --example icon -- $(BUILD)/icon.iconset
	@iconutil -c icns $(BUILD)/icon.iconset -o $(ICON)
	@echo "Wrote $(ICON)"

clean:
	rm -rf $(BUILD) target
