#!/usr/bin/env bash
# Linker-wrapper: превращает cc-аргументы от rustc в аргументы rust-lld (gnu flavor).
# Нужен для кросс-сборки musl-таргетов без внешних тулчейнов: хостовый cc/ld
# не понимает aarch64/arm флаги (--fix-cortex-a53-843419 и т.п.) и чужие .o.
# LLD: явный путь к rust-lld, иначе — из sysroot текущего rustc.
set -euo pipefail

LLD="${LLD:-}"
if [[ -z "$LLD" ]]; then
  SYSROOT="$(rustc --print sysroot)"
  LLD="$SYSROOT/lib/rustlib/$(rustc -vV | awk '/^host:/ {print $2}')/bin/rust-lld"
fi

args=()
for a in "$@"; do
  case "$a" in
    # драйверные флаги gcc — lld их не знает, на результат не влияют
    -nostartfiles|-no-pie|-nodefaultlibs|-nostdlib*|-pie|-no-pie|-static-libgcc|-rdynamic)
      ;;
    -Wl,*)
      inner="${a#-Wl,}"
      IFS=',' read -ra parts <<< "$inner"
      for p in "${parts[@]}"; do
        case "$p" in
          # erratum-туннели: host-ld не знает, для наших плат не критично
          --fix-cortex-*) ;;
          *) args+=("$p") ;;
        esac
      done
      ;;
    *) args+=("$a") ;;
  esac
done

exec "$LLD" -flavor gnu "${args[@]}"
