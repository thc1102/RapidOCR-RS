CARGO ?= cargo
BIN := target/release/rapidocr-rs
TIER ?= small
ORT_ENV = ORT_LIB_PATH="$$(./scripts/fetch_ort.sh)" ORT_PREFER_DYNAMIC_LINK=1

.PHONY: build release test fmt fmt-check lint models check smoke glibc228 package

build:
	./scripts/build.sh --debug

release:
	./scripts/build.sh

test:
	$(ORT_ENV) $(CARGO) test

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

lint:
	$(ORT_ENV) $(CARGO) clippy --all-targets -- -D warnings

models:
	./scripts/fetch_models.sh $(TIER)

check: release
	./$(BIN) check --tier $(TIER)

smoke: release
	./scripts/smoke_sidecar.sh

glibc228:
	./scripts/docker_build_glibc228.sh

package: release
	./scripts/package_release.sh
