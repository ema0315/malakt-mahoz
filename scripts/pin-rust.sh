#!/bin/sh
set -eu

pinned=$(tr -d '\r' < rust-toolchain.toml | sed -n 's/^channel = "\(.*\)"$/\1/p')
mise exec -- rustup default "$pinned"
for toolchain in $(mise exec -- rustup toolchain list --quiet | tr -d '\r'); do
  case "$toolchain" in
    "$pinned"-*) ;;
    *) mise exec -- rustup toolchain uninstall "$toolchain" ;;
  esac
done
mise exec -- rustup toolchain list
