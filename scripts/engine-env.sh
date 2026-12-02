# shellcheck shell=sh
# engine-env.sh -- the environment the engine resolves its system libraries in.
# Sourced by build-engine.sh, which builds in it, and engine-key.sh, which names
# the libraries a build would link; sharing it keeps the two resolving alike.
# Set here, not in the CI workflow: a later setup step overwrites that env.
# POSIX sh.

# macOS and Linux: link the engine's C libraries (ICU, freetype, graphite2, libpng,
# libxslt, ...) statically, so a package needs nothing installed first and the .deb
# names no versioned library package. tectonic_dep_support's semi-static mode links
# every library whose lib<name>.a is on the pkg-config path statically and leaves the
# system ones (libc, libstdc++, libz) dynamic; PKG_CONFIG_ALL_STATIC makes pkg-config
# report the private dependencies too. Homebrew and the -dev packages ship .a files for
# most of them; the few that do not (graphite2 everywhere, libxml2 and libxslt on
# Linux) build-engine.sh builds from checksum-pinned releases into a prefix that comes
# first on the pkg-config path. package-smoke.py fails if a shipped binary links a
# library outside the system's.
case "$(uname -s)" in
    (Darwin | Linux) export TECTONIC_PKGCONFIG_FORCE_SEMI_STATIC=1 PKG_CONFIG_ALL_STATIC=1 ;;
esac

# Homebrew's icu4c is keg-only, so pkg-config does not see it unless asked.
if [ "$(uname -s)" = Darwin ] && command -v brew >/dev/null 2>&1; then
    icu_pc="$(brew --prefix icu4c 2>/dev/null)/lib/pkgconfig"
    if [ -d "$icu_pc" ]; then
        PKG_CONFIG_PATH="$icu_pc${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
        export PKG_CONFIG_PATH
    fi
fi
