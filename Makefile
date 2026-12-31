# SPDX-License-Identifier: MPL-2.0

# =========================== Makefile options. ===============================

# Global build options.
TARGET_ARCH ?= x86_64
BENCHMARK ?= none
BOOT_METHOD ?= grub-rescue-iso
BOOT_PROTOCOL ?= multiboot2
ENABLE_KVM ?= 1
KVM_EXISTS = $(shell test -c /dev/kvm && echo 1 || echo 0)
INTEL_TDX ?= 0
ACCEPT_MEMORY_MODE ?= lazy
MEM ?= 8G
OVMF ?= on
RELEASE ?= 0
RELEASE_LTO ?= 0
LOG_LEVEL ?= error
SCHEME ?= ""
SMP ?= 1
OSTD_TASK_STACK_SIZE_IN_PAGES ?= 64
FEATURES ?=
ENABLE_RAID_TEST ?= 0
NO_DEFAULT_FEATURES ?= 0
BASELINE_ASTERINAS ?= 0
# TOML file of kernel command-line parameters (see `kcmd_configs/default.toml`).
KCMD_CONFIG ?= kcmd_configs/default.toml
RUSTFLAGS ?=
COVERAGE ?= 0
INITRAMFS ?= on
CMDLINE ?=

# Specify the primary system console (supported: tty0, ttyS0, hvc0).
# - tty0: The active virtual terminal (VT).
# - ttyS0: The serial (UART) terminal.
# - hvc0: The virtio-console terminal.
# Asterinas will automatically fall back to tty0 if hvc0 is not available.
# Note that currently the virtual terminal (tty0) can only work with
# linux-efi-handover64 and linux-efi-pe64 boot protocol.
ifeq ($(SCHEME), sifive_u)
CONSOLE ?= ttyS0
else
CONSOLE ?= hvc0
endif
# End of global build options.

# GDB debugging and profiling options.
GDB_TCP_PORT ?= 1234
GDB_PROFILE_FORMAT ?= flame-graph
GDB_PROFILE_COUNT ?= 200
GDB_PROFILE_INTERVAL ?= 0.1
# End of GDB options.

# The Makefile provides a way to run arbitrary tests in the kernel
# mode using the kernel command line.
# Here are the options for the auto test feature.
AUTO_TEST ?= none
# Specify whether to build conformance tests under `test/initramfs/src/conformance`.
ifeq ($(AUTO_TEST), conformance)
ENABLE_CONFORMANCE_TEST := true
else
ENABLE_CONFORMANCE_TEST ?= false
endif
CONFORMANCE_TEST_SUITE ?= ltp
CONFORMANCE_TEST_WORKDIR ?= /tmp
# Comma-separated extra blocklists for conformance runners.
# - `gvisor` treats each entry as a directory relative to its runner directory,
#   and loads a per-test blocklist file from that directory.
# - `kselftest` treats each entry as a blocklist file relative to its runner
#   directory, and appends that file directly.
CONFORMANCE_TEST_EXTRA_BLOCKLISTS ?= ""
# Comma-separated tests to run within the selected conformance suite.
#
# This variable allows one to select one or multiple tests to run.
# When this environment variable is present,
# the blocklist of a conformance test will be ignored.
#
# - gvisor:    a test *binary* name, e.g. `epoll_test` (narrow the cases inside
#              it with `CONFORMANCE_TEST_GVISOR_FILTER`).
# - kselftest: a `<collection>:<case>` entry, e.g. `timers:posix_timers`.
# - ltp:       a syscall testcase id, e.g. `rename01`.
# - pjdfstest: a test case path, e.g. `rename/24.t`.
# - xfstests:  a test id, e.g. `generic/001`.
# - erofstest: a test id, e.g. `erofs/002`.
CONFORMANCE_TEST_SELECTOR ?= ""
# gVisor-only positive gtest filter, applied inside one selected gVisor test
# binary, e.g. `EpollTest.CloseFile:EpollTest.Oneshot`.
CONFORMANCE_TEST_GVISOR_FILTER ?= ""
# Parameters for xfstests.
XFSTESTS_FS_TYPE ?= ext2
XFSTESTS_RUNLIST ?= short.list
XFSTESTS_DISK_SIZE ?= 12G

# Parameters for pjdfstest. Supported value: 'ext2', 'ramfs'.
PJDFSTEST_FS_TYPE ?= ext2

# Specify whether to build regression tests under `test/initramfs/src/regression`.
ENABLE_REGRESSION_TEST ?= false
# End of auto test features.

# Network settings
# NETDEV possible values are user, tap, and none. SCHEME=microvm does not support none.
NETDEV ?= user
VHOST ?= off
# The name server listed by /etc/resolv.conf inside the Asterinas VM
DNS_SERVER ?= none
# End of network settings

# Docker settings
# Name that the long-running container will use
DOCKER_CONTAINER_NAME ?= mariposa-$(shell whoami)
# End of docker settings

# Rust cache
DOCKER_RUST_CACHE_LOCATION ?= $(shell pwd)/.cache

# venv directory for Python virtual environment
VENV_DIR ?= $(shell pwd)/.venv

# Virtio-fs settings. Set VIRTIOFS=on to attach a virtio-fs device. Set
# VIRTIOFS_SCRATCH=on to attach a second device (requires VIRTIOFS=on).
# VIRTIOFS_CACHE accepts auto, always, never, or metadata.
VIRTIOFS ?= off
VIRTIOFS_SCRATCH ?= off
VIRTIOFS_CACHE ?= auto
# End of Virtio-fs settings.

# NixOS settings
NIXOS_DISK_SIZE_IN_MB ?= 16384
NIXOS_DISABLE_SYSTEMD ?= false
# The following option is only effective when NIXOS_DISABLE_SYSTEMD is set to 'true'.
# Use a login shell to ensure that environment variables are initialized correctly.
NIXOS_STAGE_2_INIT ?= /bin/sh -l
# End of NixOS settings

# ISO installer settings
AUTO_INSTALL ?= true
# End of ISO installer settings

# Cachix binary cache settings
CACHIX_AUTH_TOKEN ?=
RELEASE_CACHIX_NAME ?=
RELEASE_SUBSTITUTER ?=
RELEASE_TRUSTED_PUBLIC_KEY ?=
DEV_CACHIX_NAME ?=
DEV_SUBSTITUTER ?=
DEV_TRUSTED_PUBLIC_KEY ?=
# End of Cachix binary cache settings

# Python formatting settings
# Directories to search for python files
PYTHON_PROJECTS= \
	kernel/core/comps/mariposa_data_capture/python \
	kernel/core/comps/raid/python \
	tools \
	mariposa-cli
# Specific files for format which are not .py
EXTRA_PYTHON_FILES= \
	tools/howdone/howdone
# End of python formatting settings

# ========================= End of Makefile options. ==========================

include test/initramfs/ext4.mk

export OSDK_TARGET_ARCH=$(TARGET_ARCH)

SHELL := /bin/bash

CARGO_OSDK := ~/.cargo/bin/cargo-osdk

# Common arguments for `cargo osdk` `build`, `run` and `test` commands.
CARGO_OSDK_COMMON_ARGS :=
# The build arguments also apply to the `cargo osdk run` command.
CARGO_OSDK_BUILD_ARGS := --kcmd-args="loglevel=$(LOG_LEVEL)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="earlycon"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="console=$(CONSOLE)"
ifneq ($(strip $(CMDLINE)),)
CARGO_OSDK_BUILD_ARGS += $(foreach arg,$(CMDLINE),--kcmd-args="$(arg)")
endif
CARGO_OSDK_TEST_ARGS := --kcmd-args="earlycon"
# Common arguments for all `cargo clippy` and `cargo osdk clippy` commands.
CLIPPY_COMMON_ARGS :=

# Rust Cache
CARGO_CACHE := $(DOCKER_RUST_CACHE_LOCATION)/cargo
RUSTUP_CACHE := $(DOCKER_RUST_CACHE_LOCATION)/rustup

# Persistent Bash history - .bash_history is persisted between container invocations to make
# development easier.
BASH_HISTORY := $(DOCKER_RUST_CACHE_LOCATION)/.bash_history

# Docker Configs
DOCKER_TAG := ldosproject/asterinas
DOCKER_IMAGE := $(shell cat DOCKER_IMAGE_VERSION)
DOCKER_IMAGE_TAG := $(DOCKER_TAG):$(DOCKER_IMAGE)
DOCKER_RUN_ARGS := --network=host --privileged --device=/dev/kvm
DOCKER_MOUNTS := -v $(shell pwd):/root/asterinas -v $(CARGO_CACHE):/root/.cargo -v $(RUSTUP_CACHE):/root/.rustup
DOCKER_MOUNTS += -v /dev:/dev
DOCKER_MOUNTS += -v $(BASH_HISTORY):/root/.bash_history

ifeq ($(AUTO_TEST), conformance)
CARGO_OSDK_BUILD_ARGS += --kcmd-args="CONFORMANCE_TEST_SUITE=$(CONFORMANCE_TEST_SUITE)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="CONFORMANCE_TEST_WORKDIR=$(CONFORMANCE_TEST_WORKDIR)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="CONFORMANCE_TEST_EXTRA_BLOCKLISTS=$(CONFORMANCE_TEST_EXTRA_BLOCKLISTS)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="CONFORMANCE_TEST_SELECTOR=$(CONFORMANCE_TEST_SELECTOR)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="CONFORMANCE_TEST_GVISOR_FILTER=$(CONFORMANCE_TEST_GVISOR_FILTER)"
ifeq ($(CONFORMANCE_TEST_SUITE), xfstests)
include test/initramfs/src/conformance/xfstests/build_config.mk
CARGO_OSDK_BUILD_ARGS += --kcmd-args="XFSTESTS_FS_TYPE=$(XFSTESTS_FS_TYPE)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="XFSTESTS_RUNLIST=$(XFSTESTS_RUNLIST)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="XFSTESTS_TEST_DEV=$(XFSTESTS_TEST_DEV)"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="XFSTESTS_SCRATCH_DEV=$(XFSTESTS_SCRATCH_DEV)"
else ifeq ($(CONFORMANCE_TEST_SUITE), erofstest)
include test/initramfs/src/conformance/erofstest/build_config.mk
endif
ifeq ($(CONFORMANCE_TEST_SUITE), pjdfstest)
CARGO_OSDK_BUILD_ARGS += --kcmd-args="PJDFSTEST_FS_TYPE=$(PJDFSTEST_FS_TYPE)"
endif
CARGO_OSDK_BUILD_ARGS += --init-args="/opt/run_conformance_test.sh"
else ifeq ($(AUTO_TEST), regression)
ENABLE_REGRESSION_TEST := true
CARGO_OSDK_BUILD_ARGS += --kcmd-args="INTEL_TDX=$(INTEL_TDX)"
# Enable the kernel-side OQFS test OQueues used by the userspace oqfs regression tests.
CARGO_OSDK_BUILD_ARGS += --kcmd-args="oqfs_test.enable"
CARGO_OSDK_BUILD_ARGS += --init-args="/test/run_regression_test.sh"
else ifeq ($(AUTO_TEST), raid)
ENABLE_REGRESSION_TEST := true
CARGO_OSDK_BUILD_ARGS += --init-args="/test/raid1.sh"
KCMD_CONFIG = kcmd_configs/raid_test.toml
else ifeq ($(AUTO_TEST), sched_userspace)
# Checks CPU migration through the `userspace` CPU-selection policy. Needs `SMP` of at least 2.
ENABLE_REGRESSION_TEST := true
CARGO_OSDK_BUILD_ARGS += --init-args="/test/sched_userspace.sh"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="sched.select_cpu=userspace"
else ifeq ($(AUTO_TEST), oqbench)
# Smoke test for the OQFS round-trip microbenchmark: a small run proving the kernel thread <->
# userspace peer pipeline completes a clean round trip and the samples reach the capture device. The
# host CLI in `tools/oqbench` drives real runs. No `--init-args` are needed: `init` starts the
# userspace peer, and powers the machine off once the peer returns.
CARGO_OSDK_BUILD_ARGS += --kcmd-args="oqbench.enable"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="oqbench.iterations=2000"
CARGO_OSDK_BUILD_ARGS += --kcmd-args="oqbench.timeout_ms=2000"
else ifeq ($(AUTO_TEST), boot)
CARGO_OSDK_BUILD_ARGS += --init-args="/test/boot_hello.sh"
else ifeq ($(AUTO_TEST), vsock)
ENABLE_REGRESSION_TEST := true
export VSOCK=on
CARGO_OSDK_BUILD_ARGS += --init-args="/test/run_vsock_test.sh"
endif

ifeq ($(RELEASE_LTO), 1)
CARGO_OSDK_COMMON_ARGS += --profile release-lto
OSTD_TASK_STACK_SIZE_IN_PAGES = 64
else ifeq ($(RELEASE), 1)
CARGO_OSDK_COMMON_ARGS += --release
	ifeq ($(TARGET_ARCH), riscv64)
	# FIXME: Unwinding in RISC-V seems to cost more stack space, so we increase
	# the stack size for it. This may need further investigation.
	# See https://github.com/asterinas/asterinas/pull/2383#discussion_r2307673156
	OSTD_TASK_STACK_SIZE_IN_PAGES = 16
	else
	OSTD_TASK_STACK_SIZE_IN_PAGES = 16
	endif
endif

# If the BENCHMARK is set, we will run the benchmark in the kernel mode.
ifneq ($(BENCHMARK), none)
CARGO_OSDK_BUILD_ARGS += --init-args="/benchmark/common/bench_runner.sh $(BENCHMARK) asterinas"
endif

# If INITARGS is set, it will be passed as arguments to the init process in the VM. By default it is a command to be
# launched instead of the shell.
INITARGS ?=
CARGO_OSDK_BUILD_ARGS += $(foreach ARG, $(INITARGS), --init-args="$(ARG)")

# Added after the Makefile's own kernel args and before `KCMDARGS`; on a repeated parameter the later
# value wins. Errors are reported by `check_kcmd_config`, so only targets that build the kernel fail.
KCMD_CONFIG_ARGS := $(shell python3 tools/kcmd_config.py $(KCMD_CONFIG) 2>/dev/null)
ifneq ($(filter true,$(XFSTESTS_NEEDS_BLOCK_DEVICES) $(EROFSTEST_NEEDS_BLOCK_DEVICES)),)
# The conformance disks occupy the usual RAID member slots.
KCMD_CONFIG_ARGS := $(filter-out raid.% data_capture.%,$(KCMD_CONFIG_ARGS))
endif
CARGO_OSDK_BUILD_ARGS += $(foreach ARG, $(KCMD_CONFIG_ARGS), --kcmd-args="$(ARG)")

# If KCMDARGS is set, it will be passed as kernel command line args. In the kernel you can access these via KCmdlineArg.
KCMDARGS ?=
CARGO_OSDK_BUILD_ARGS += $(foreach ARG, $(KCMDARGS), --kcmd-args="$(ARG)")

ifeq ($(INTEL_TDX), 1)
	ifeq ($(filter $(ACCEPT_MEMORY_MODE),lazy eager),)
	$(error ACCEPT_MEMORY_MODE must be one of: lazy, eager)
	endif
BOOT_PROTOCOL = linux-efi-handover64
CARGO_OSDK_COMMON_ARGS += --scheme tdx
CARGO_OSDK_BUILD_ARGS += --kcmd-args="accept_memory=$(ACCEPT_MEMORY_MODE)"
CARGO_OSDK_TEST_ARGS += --kcmd-args="accept_memory=$(ACCEPT_MEMORY_MODE)"
endif

ifneq (,$(filter multiboot pvh,$(BOOT_PROTOCOL)))
BOOT_METHOD = vmm-direct
endif

ifeq ($(BOOT_PROTOCOL), pvh)
override FEATURES += pvh_boot
endif

ifeq ($(SCHEME), microvm)
BOOT_METHOD = vmm-direct
endif

ifeq ($(SCHEME), "")
	ifeq ($(TARGET_ARCH), riscv64)
	SCHEME = riscv
	else ifeq ($(TARGET_ARCH), loongarch64)
	SCHEME = loongarch
	else ifeq ($(TARGET_ARCH), aarch64)
	SCHEME = aarch64
	endif
endif

ifneq ($(SCHEME), "")
CARGO_OSDK_COMMON_ARGS += --scheme $(SCHEME)
else
CARGO_OSDK_COMMON_ARGS += --boot-method="$(BOOT_METHOD)"
endif

# Feature for RAID test.
ifeq ($(ENABLE_RAID_TEST),1)
FEATURES := $(strip $(FEATURES) raid_test)
endif

ifeq ($(COVERAGE), 1)
CARGO_OSDK_COMMON_ARGS += --coverage
endif

ifdef FEATURES
CARGO_OSDK_COMMON_ARGS += --features="$(FEATURES)"
endif
ifeq ($(NO_DEFAULT_FEATURES), 1)
CARGO_OSDK_COMMON_ARGS += --no-default-features
endif

ifeq ($(BASELINE_ASTERINAS), 1)
RUSTFLAGS += --cfg=baseline_asterinas
CLIPPY_COMMON_ARGS += --cfg=baseline_asterinas -A unused-imports -A dead-code -A unfulfilled-lint-expectations -A redundant-imports
endif

# To test the linux-efi-handover64 boot protocol, we need to use Debian's
# GRUB release, which is installed in /usr/bin in our Docker image.
GRUB_MKRESCUE ?= /usr/bin/grub-mkrescue
ifeq ($(BOOT_PROTOCOL), linux-efi-handover64)
CARGO_OSDK_COMMON_ARGS += --grub-mkrescue="$(GRUB_MKRESCUE)" --grub-boot-protocol="linux"
else ifeq ($(BOOT_PROTOCOL), linux-efi-pe64)
CARGO_OSDK_COMMON_ARGS += --grub-boot-protocol="linux"
else ifeq ($(BOOT_PROTOCOL), linux-legacy32)
CARGO_OSDK_COMMON_ARGS += --linux-x86-legacy-boot --grub-boot-protocol="linux" --strip-elf
else ifeq ($(BOOT_PROTOCOL), pvh)
# PVH uses the vmm-direct boot method, so there is no GRUB boot protocol to pass.
else
CARGO_OSDK_COMMON_ARGS += --grub-boot-protocol=$(BOOT_PROTOCOL)
endif

ifeq ($(ENABLE_KVM), 1)
	ifeq ($(shell [ -e /dev/kvm ] && [ "$$(uname -m)" = "$(TARGET_ARCH)" ] && echo yes),yes)
	CARGO_OSDK_COMMON_ARGS += --qemu-args="-accel kvm"
	endif
endif

# Skip GZIP to make encoding and decoding of initramfs faster
ifeq ($(INITRAMFS_SKIP_GZIP),1)
CARGO_OSDK_INITRAMFS_OPTION := --initramfs=$(abspath test/initramfs/build/initramfs.cpio)
else
CARGO_OSDK_INITRAMFS_OPTION := --initramfs=$(abspath test/initramfs/build/initramfs.cpio.gz)
endif

ifeq ($(INITRAMFS),on)
CARGO_OSDK_COMMON_ARGS += $(CARGO_OSDK_INITRAMFS_OPTION)
endif
CARGO_OSDK_VIRTIOFSD := ./tools/run_virtiofsd.sh --cache-mode $(VIRTIOFS_CACHE) --work-dir
ifeq ($(VIRTIOFS),on)
# Each Make invocation gets an isolated virtio-fs work directory under /tmp.
VIRTIOFS_WORK_DIR := $(shell mktemp -d -p /tmp asterinas-virtiofs-XXXXXX)
CARGO_OSDK_COMMON_ARGS += --qemu-with-daemon="$(CARGO_OSDK_VIRTIOFSD) $(VIRTIOFS_WORK_DIR)"
endif
ifeq ($(VIRTIOFS_SCRATCH),on)
CARGO_OSDK_COMMON_ARGS += --qemu-with-daemon="$(CARGO_OSDK_VIRTIOFSD) $(VIRTIOFS_WORK_DIR)/scratch"
endif

CARGO_OSDK_BUILD_ARGS += $(CARGO_OSDK_COMMON_ARGS)
CARGO_OSDK_TEST_ARGS += $(CARGO_OSDK_COMMON_ARGS)

# Pass make variables to all subdirectory makes
export

# OSDK dependencies
OSDK_SRC_FILES := \
	$(shell find osdk/Cargo.toml osdk/Cargo.lock osdk/src -type f)

.PHONY: all
all: kernel

# Install or update OSDK from source
# To uninstall, do `cargo uninstall cargo-osdk`
.PHONY: install_osdk
install_osdk:
	@# The `OSDK_LOCAL_DEV` environment variable is used for local development
	@# without the need to publish the changes of OSDK's self-hosted
	@# dependencies to `crates.io`.
	OSDK_LOCAL_DEV=1 cargo install cargo-osdk --path osdk

# This will install and update OSDK automatically
$(CARGO_OSDK): $(OSDK_SRC_FILES)
	@$(MAKE) --no-print-directory install_osdk

.PHONY: check_osdk
check_osdk:
	@./tools/clippy_check.sh osdk -- $(CLIPPY_COMMON_ARGS)

.PHONY: test_osdk
test_osdk:
	cd osdk && \
		OSDK_LOCAL_DEV=1 cargo build && \
		OSDK_LOCAL_DEV=1 cargo test

.PHONY: check_kcmd_config
check_kcmd_config:
	@echo "Kernel command-line config $(KCMD_CONFIG):"
	@python3 tools/kcmd_config.py $(KCMD_CONFIG) \
		|| (echo "Error: cannot read the kernel command-line config '$(KCMD_CONFIG)'"; exit 1)

.PHONY: check_vdso
check_vdso:
	@# Checking `VDSO_LIBRARY_DIR` environment variable
	@if [ -z "$(VDSO_LIBRARY_DIR)" ]; then \
		echo "Error: the VDSO_LIBRARY_DIR environment variable must be given."; \
		echo "    This variable points to a directory that provides Linux's vDSO files,"; \
		echo "    which is required to build Asterinas. Search for VDSO_LIBRARY_DIR"; \
		echo "    in Asterinas's Dockerfile for more information."; \
		exit 1; \
	fi

.PHONY: initramfs
initramfs: check_vdso
	@$(MAKE) --no-print-directory -C test/initramfs initramfs-boot-images

.PHONY: rootfs
rootfs: check_vdso
	@$(MAKE) --no-print-directory -C test/initramfs rootfs-boot-images

# Build the kernel with an initramfs
.PHONY: kernel
kernel: kernel_fpu check_kcmd_config $(CARGO_OSDK)
ifeq ($(INITRAMFS),on)
kernel: initramfs
else
kernel: rootfs
endif
kernel:
	@cd kernel && RUSTC_WRAPPER=$(abspath tools/rustc-wrapper.sh) cargo osdk build $(CARGO_OSDK_BUILD_ARGS)

# Build with fresh Cargo artifacts so every proc macro writes its metadata records.
.PHONY: oqueue_metadata
oqueue_metadata:
	@mkdir -p target
	@set -e; \
		output=$$(mktemp -d "$(CURDIR)/target/oqueue-metadata.XXXXXX"); \
		OQUEUE_METADATA_DIR="$$output/records" CARGO_TARGET_DIR="$$output/target" \
		CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 \
			$(MAKE) --no-print-directory kernel BASELINE_ASTERINAS=0; \
		python3 tools/oqueue_metadata.py "$$output/records" \
			--expect-crate ostd --expect-crate aster_core \
			--output "$$output/combined.json" --per-crate-dir "$$output/crates"; \
		echo "OQueue metadata: $$output/combined.json"

.PHONY: kernel_fpu
kernel_fpu:
	@if [ "$(TARGET_ARCH)" = "x86_64" ]; then \
		RUSTC_WRAPPER=$(abspath tools/rustc-wrapper.sh) cargo build -p mariposa-fpu --target x86_64-unknown-none --target-dir target/osdk; \
	fi

# Build the kernel with an initramfs and then run it
.PHONY: run_kernel
run_kernel: kernel_fpu check_kcmd_config $(CARGO_OSDK)
ifeq ($(INITRAMFS),on)
run_kernel: initramfs
else
run_kernel: rootfs
endif
run_kernel:
	@cd kernel && RUSTC_WRAPPER=$(abspath tools/rustc-wrapper.sh) cargo osdk run $(CARGO_OSDK_BUILD_ARGS)
# Check the running status of auto tests from the QEMU log
# TODO(arthurp, https://github.com/ldos-project/asterinas/issues/237): Using `^` to anchor to the
# beginning of the line is probably better. But the dataloss bug makes that spuriously fail.
ifeq ($(AUTO_TEST), conformance)
	@tail --lines 100 qemu.log | grep -q "All conformance tests passed." \
		|| (echo "Conformance test failed" && exit 1)
else ifeq ($(AUTO_TEST), regression)
	@tail --lines 100 qemu.log | grep -q "All regression tests passed." \
		|| (echo "Regression test failed" && exit 1)
else ifeq ($(AUTO_TEST), boot)
	@tail --lines 100 qemu.log | grep -q "Successfully booted." \
		|| (echo "Boot test failed" && exit 1)
else ifeq ($(AUTO_TEST), raid)
	@tail --lines 100 qemu.log | grep -q "All raid1 test passed" \
		|| (echo "RAID test failed" && exit 1)
else ifeq ($(AUTO_TEST), sched_userspace)
	@tail --lines 100 qemu.log | grep -q "All sched_userspace test passed" \
		|| (echo "sched_userspace test failed" && exit 1)
else ifeq ($(AUTO_TEST), oqbench)
	@tail --lines 100 qemu.log | grep -q "MARIPOSA_BENCH|end oqueue_roundtrip" \
		|| (echo "oqbench round trip did not complete" && exit 1)
else ifeq ($(AUTO_TEST), vsock)
	@tail --lines 100 qemu.log | grep -q "Vsock test passed." \
		|| (echo "Vsock test failed" && exit 1)
endif

# Build the Asterinas NixOS ISO installer image
.PHONY: iso
iso: BOOT_PROTOCOL = linux-efi-handover64
iso:
	@make kernel
	@if [ -n "$(NIXOS_TEST_SUITE)" ]; then \
		$(MAKE) --no-print-directory -C test/nixos iso; \
	else \
		./tools/nixos/build_iso.sh; \
	fi

# Build the Asterinas NixOS ISO installer image and then do installation
.PHONY: run_iso
run_iso: OVMF = off
run_iso:
	@./tools/nixos/run.sh iso

# Create an Asterinas NixOS installation on host
.PHONY: nixos
nixos: BOOT_PROTOCOL = linux-efi-handover64
nixos:
	@make kernel
	@if [ -n "$(NIXOS_TEST_SUITE)" ]; then \
		$(MAKE) --no-print-directory -C test/nixos nixos; \
	else \
		./tools/nixos/build_nixos.sh; \
	fi

# After creating a Asterinas NixOS installation (via either the `run_iso` or `nixos` target),
# run the NixOS
.PHONY: run_nixos
run_nixos: OVMF = off
run_nixos:
	@if [ -n "$(NIXOS_TEST_SUITE)" ]; then \
		$(MAKE) --no-print-directory -C test/nixos run_nixos; \
	else \
		./tools/nixos/run.sh nixos; \
	fi

# Build the Asterinas NixOS patched packages
.PHONY: cachix
cachix:
	@nix-build distro/cachix \
		--option extra-substituters "${RELEASE_SUBSTITUTER} ${DEV_SUBSTITUTER}" \
		--option extra-trusted-public-keys "${RELEASE_TRUSTED_PUBLIC_KEY} ${DEV_TRUSTED_PUBLIC_KEY}" \
		--out-link cachix.list

# Push the Asterinas NixOS patched packages to Cachix
.PHONY: push_cachix
push_cachix: USE_RELEASE_CACHE ?= 0
push_cachix: cachix
ifeq ($(USE_RELEASE_CACHE), 1)
	@cachix push $(RELEASE_CACHIX_NAME) < cachix.list
else
	@cachix push $(DEV_CACHIX_NAME) < cachix.list
endif

.PHONY:
kill_qemu:
	pkill qemu-system-x86

.PHONY: gdb_server
gdb_server: check_kcmd_config initramfs $(CARGO_OSDK)
	@[ $(ENABLE_KVM) -eq 1 ] && \
		([ $(KVM_EXISTS) -eq 1 ] || \
			echo Warning: KVM not present on your system)
	@cd kernel && cargo osdk run $(CARGO_OSDK_BUILD_ARGS) --gdb-server wait-client,vscode,addr=:$(GDB_TCP_PORT)

.PHONY: gdb_client
gdb_client: initramfs $(CARGO_OSDK)
	@[ $(ENABLE_KVM) -eq 1 ] && \
		([ $(KVM_EXISTS) -eq 1 ] || \
			echo Warning: KVM not present on your system)
	@cd kernel && cargo osdk debug $(CARGO_OSDK_BUILD_ARGS) --remote :$(GDB_TCP_PORT)

.PHONY: profile_server
profile_server: check_kcmd_config initramfs $(CARGO_OSDK)
	@[ $(ENABLE_KVM) -eq 1 ] && \
		([ $(KVM_EXISTS) -eq 1 ] || \
			echo Warning: KVM not present on your system)
	@cd kernel && cargo osdk run $(CARGO_OSDK_BUILD_ARGS) --gdb-server addr=:$(GDB_TCP_PORT)

.PHONY: profile_client
profile_client: initramfs $(CARGO_OSDK)
	@cd kernel && cargo osdk profile $(CARGO_OSDK_BUILD_ARGS) --remote :$(GDB_TCP_PORT) \
		--samples $(GDB_PROFILE_COUNT) --interval $(GDB_PROFILE_INTERVAL) --format $(GDB_PROFILE_FORMAT)

.PHONY: test
test: NON_DEFAULT_PACKAGE_NAMES = \
	$(shell ./tools/print_workspace_members.sh --non-default-ones --package-names)
test: TEST_PACKAGE_NAMES = \
	$(filter-out linux-bzimage-setup,$(NON_DEFAULT_PACKAGE_NAMES))
test:
	@if [ -n "$(TEST_PACKAGE_NAMES)" ]; then \
		cargo test $(addprefix -p ,$(TEST_PACKAGE_NAMES)); \
	fi

PYTHON_REQUIREMENTS_DIRS = \
	kernel/core/comps/mariposa_data_capture/python \
	kernel/core/comps/raid/python \
	ldos/policy_explorer \
	tools/howdone

# Touch file marking a populated .venv; rebuilt when any requirements file changes.
$(VENV_DIR)/last_updated: \
	$(addsuffix /requirements.txt,$(PYTHON_REQUIREMENTS_DIRS))
$(VENV_DIR)/last_updated:
	python3 -m venv $(VENV_DIR)
	@ok=1; \
	for dir in $(PYTHON_REQUIREMENTS_DIRS); do \
		echo "cd $$dir && $(VENV_DIR)/bin/python -m pip install -r requirements.txt"; \
		(cd $$dir && $(VENV_DIR)/bin/python -m pip install -r requirements.txt) \
			|| { echo "Error: failed to install Python requirements in $$dir"; ok=0; }; \
	done; \
	[ $$ok -eq 1 ] && touch $(VENV_DIR)/last_updated

.PHONY: venv
venv: $(VENV_DIR)/last_updated

.PHONY: pytest
pytest: venv
pytest: PYTHON_TEST_DIRS = \
	kernel/core/comps/mariposa_data_capture/python \
	tools
pytest:
	@for dir in $(PYTHON_TEST_DIRS); do \
		$(VENV_DIR)/bin/python -m pytest $$dir; \
	done

.PHONY: ktest
ktest: CONSOLE = ttyS0
ktest: kernel_fpu initramfs $(CARGO_OSDK)
	@# cargo-osdk tests default workspace members.
	@# `linux-bzimage-setup` is left out of `default-members`
	@# because it is hard to unit test.
	@RUSTC_WRAPPER=$(abspath tools/rustc-wrapper.sh) cargo osdk test $(CARGO_OSDK_TEST_ARGS)


.PHONY: early_boot_test
early_boot_test: initramfs $(CARGO_OSDK)
	@dir=ostd/tests/early-boot-test-kernel; \
	echo "cd $$dir && cargo osdk run"; \
	(cd $$dir && cargo osdk run) || exit 1;

.PHONY: docs
docs: private DEFAULT_PACKAGE_NAMES = \
	$(shell ./tools/print_workspace_members.sh --default-ones --package-names)
docs: private DEFAULT_NON_CORE_PACKAGE_NAMES = \
	$(filter-out aster-core,$(DEFAULT_PACKAGE_NAMES))
docs: private NON_DEFAULT_PACKAGE_NAMES = \
	$(shell ./tools/print_workspace_members.sh --non-default-ones --package-names)
docs: private DOC_NON_DEFAULT_PACKAGE_NAMES = \
	$(filter-out linux-bzimage-setup,$(NON_DEFAULT_PACKAGE_NAMES))
docs: $(CARGO_OSDK)
	@if [ -n "$(DEFAULT_NON_CORE_PACKAGE_NAMES)" ]; then \
		RUSTDOCFLAGS="-Dwarnings" cargo osdk doc $(addprefix -p ,$(DEFAULT_NON_CORE_PACKAGE_NAMES)) --no-deps; \
	fi
	@if [ -n "$(DOC_NON_DEFAULT_PACKAGE_NAMES)" ]; then \
		RUSTDOCFLAGS="-Dwarnings" cargo doc $(addprefix -p ,$(DOC_NON_DEFAULT_PACKAGE_NAMES)) --no-deps; \
	fi
	@# The aster-core crate is primarily composed of private items.
	@# Include --document-private-items to fully check internal documentation.
	@RUSTDOCFLAGS="-Dwarnings --document-private-items -Arustdoc::private_intra_doc_links" \
		cargo osdk doc -p aster-core --no-deps
	@if [ "$(TARGET_ARCH)" = "x86_64" ]; then \
		cd ostd/libs/linux-bzimage/setup && RUSTDOCFLAGS="-Dwarnings" cargo osdk doc --no-deps; \
	fi

.PHONY: format
format:
	@# Trim trailing whitespace from all git-tracked, non-patch files
	@# NOTE: `--git-dir` will suppress "detected dubious ownership in repository" errors
	@git --git-dir=$$PWD/.git ls-files --no-directory | \
		grep -v '[.]patch$$' | \
		grep -v '^.claude/skills/aster-code-review$$' `# This is a symbolic link` | \
		xargs sed -i 's/ *$$//'
	@
	@# Format the code using various tools
	@./tools/format_all.sh
	@./tools/nixfmt.sh flake.nix distro tools/dev_env/nix
	@$(MAKE) --no-print-directory -C test/initramfs format
	@$(MAKE) --no-print-directory -C test/nixos format
	@black $(PYTHON_PROJECTS) $(EXTRA_PYTHON_FILES)

.PHONY: check
check: private WORKSPACE_MEMBER_DIRS = \
	$(shell ./tools/print_workspace_members.sh)
check: $(CARGO_OSDK)
	@# Check if any git-tracked, non-patch files contain trailing whitespace
	@# NOTE: `--git-dir` will suppress "detected dubious ownership in repository" errors
	@if git --git-dir=$$PWD/.git ls-files | grep -v '[.]patch$$' | xargs grep -I -d skip ' $$' | grep .; then \
		echo "Error: Files (as listed above) contain trailing whitespaces"; \
		exit 1; \
	fi
	@
	@# Check if all workspace members enable workspace lints
	@for dir in $(WORKSPACE_MEMBER_DIRS); do \
		if [[ "$$(tail -2 $$dir/Cargo.toml)" != "[lints]"$$'\n'"workspace = true" ]]; then \
			echo "Error: Workspace lints in $$dir are not enabled"; \
			exit 1; \
		fi; \
	done
	@
	@# Check formatting issues of the Rust code
	@./tools/format_all.sh --check
	@
	@# Check compilation of the Rust code
	@./tools/clippy_check.sh workspace -- $(CLIPPY_COMMON_ARGS)
	@
	@# Check Nix formatting
	@./tools/nixfmt.sh --check flake.nix distro tools/dev_env/nix
	@
	@# Check formatting issues of the C code and Nix files (regression tests)
	@$(MAKE) --no-print-directory -C test/initramfs check
	@
	@# Check formatting issues of the Rust code in NixOS tests
	@$(MAKE) --no-print-directory -C test/nixos check
	@
	@# Check typos
	@typos
	@# Check formatting issues of Nix files under distro directory
	@nixfmt --check ./distro
	@# Check python
	@black --check $(PYTHON_PROJECTS) $(EXTRA_PYTHON_FILES)

# Here we build our mount cache
# TODO make this rule depend on the dockerfile version see #34
${DOCKER_RUST_CACHE_LOCATION}/generated:
	mkdir -p ${DOCKER_RUST_CACHE_LOCATION}
	docker create --name dummy $(DOCKER_IMAGE_TAG)
	docker cp dummy:/root/.cargo ${CARGO_CACHE}
	docker cp dummy:/root/.rustup ${RUSTUP_CACHE}
	# Persistent bash history
	touch ${BASH_HISTORY}
	# Clean up dummy container
	docker rm dummy
	# Touch a file at the end to create some degree of "atomicity". If the cache
	# location exists but hasn't been initialized yet, we still need to run this
	# rule to initialize it.
	touch $@

.PHONY: docker
docker: | ${DOCKER_RUST_CACHE_LOCATION}/generated
	docker run --rm -it $(DOCKER_RUN_ARGS) $(DOCKER_MOUNTS) $(DOCKER_IMAGE_TAG)

.PHONY: docker_start
docker_start: | ${DOCKER_RUST_CACHE_LOCATION}/generated
	docker ps -a | grep $(DOCKER_CONTAINER_NAME) || \
		docker run -d --name $(DOCKER_CONTAINER_NAME) $(DOCKER_RUN_ARGS) $(DOCKER_MOUNTS) $(DOCKER_IMAGE_TAG) sleep infinity

.PHONY: docker_attach
docker_attach: docker_start
	docker exec -it $(DOCKER_CONTAINER_NAME) /bin/bash -i

.PHONY: docker_rm
docker_rm:
	docker stop $(DOCKER_CONTAINER_NAME)
	docker rm $(DOCKER_CONTAINER_NAME)

.PHONY: clean
clean:
	@echo "Cleaning up Asterinas workspace target files"
	@cargo clean
	@echo "Cleaning up OSDK workspace target files"
	@cd osdk && cargo clean
	@echo "Cleaning up mdBook output files"
	@cd book && mdbook clean
	@echo "Cleaning up test target files"
	@$(MAKE) --no-print-directory -C test/initramfs clean
	@echo "Cleaning up cached Nix outputs"
	@./tools/clean_nix_outputs.sh
	@echo "Uninstalling OSDK"
	@rm -f $(CARGO_OSDK)
	@echo "Cleaning up Python virtual environment"
	@rm -rf $(VENV_DIR)

.PHONY: clean_nix
clean_nix:
	@nix-store --gc

.PHONY: clean_cache
clean_cache:
	@if [ -f /.dockerenv ]; then \
		echo "WARNING: Cleaning the Cargo and rustup caches from within the container can break things. Run it from the host environment."; \
		fi
	rm -rf $(DOCKER_RUST_CACHE_LOCATION)

.PHONY: clean_all
clean_all: clean clean_cache
