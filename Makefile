APP := lxmusic-api-rust
TARGET ?= $(CARGO_BUILD_TARGET)
ARCH := $(if $(TARGET),$(firstword $(subst -, ,$(TARGET))),$(shell uname -m))
RELEASE_DIR := $(or $(CARGO_TARGET_DIR),target)/$(if $(TARGET),$(TARGET)/)release
BINARY := bin/$(APP)-$(ARCH)

.PHONY: all frontend clean

all: web/dist/index.html
	cargo build --release --locked$(if $(TARGET), --target "$(TARGET)")
	mkdir -p bin
	cp "$(RELEASE_DIR)/$(APP)" "$(BINARY)"
	upx -9 "$(BINARY)"

web/dist/index.html: web/index.html web/package.json web/package-lock.json web/tsconfig.json web/vite.config.ts $(shell find web/src -type f)
	$(MAKE) frontend

frontend:
	cd web && npm ci --include=dev --ignore-scripts --no-audit --no-fund && npm run build

clean:
	rm -rf -- target bin web/node_modules web/dist
