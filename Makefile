APP := lxmusic-api-rust

.PHONY: all frontend clean

all: web/dist/index.html
	cargo build --release --locked
	mkdir -p bin
	cp target/release/$(APP) bin/
	upx -9 bin/$(APP)

web/dist/index.html: web/index.html web/package.json web/package-lock.json web/tsconfig.json web/vite.config.ts $(shell find web/src -type f)
	$(MAKE) frontend

frontend:
	cd web && npm ci --include=dev --ignore-scripts --no-audit --no-fund && npm run build

clean:
	rm -rf -- target bin web/node_modules web/dist
