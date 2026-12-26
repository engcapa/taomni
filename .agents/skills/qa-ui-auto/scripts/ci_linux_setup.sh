#!/usr/bin/env bash
set -euo pipefail

# QA-only provisioning. Release packaging keeps its independent recipe.
profile="${QA_LINUX_PROFILE:-ubuntu-24.04-xvfb}"
case "$profile" in
  ubuntu-24.04-xvfb|ubuntu-22.04-x11|ubuntu-22.04-vnc|ubuntu-26.04-wayland) ;;
  *) echo "Unknown Linux QA profile: $profile" >&2; exit 2 ;;
esac

source "$(dirname "${BASH_SOURCE[0]}")/ci_linux_apt.sh"
prepare_apt_mirrors "$profile"
update_package_index
install_packages \
  libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev \
  patchelf libkrb5-dev libasound2-dev libv4l-dev libpipewire-0.3-dev libclang-dev \
  libdbus-1-dev libudev-dev libgbm-dev nasm

if [[ "${QA_OPERATION:-run}" == run ]]; then
  webdriver_package=webkit2gtk-driver
  if [[ "$profile" == ubuntu-26.04-wayland ]]; then
    webdriver_package=webkitgtk-webdriver
  fi
  # The C SDK need not pull in the versioned typelib (Jammy amd64).
  # Only the selected native fixtures actually import/initialize GTK.
  install_packages \
    "$webdriver_package" python3-tk python3-gi python3-cairo python3-gi-cairo gir1.2-gtk-3.0 gir1.2-webkit2-4.1 gir1.2-atspi-2.0 at-spi2-core \
    fonts-noto-cjk tesseract-ocr tesseract-ocr-eng tesseract-ocr-chi-sim \
    gstreamer1.0-libav gstreamer1.0-plugins-good gstreamer1.0-plugins-bad dbus-x11
  if [[ "$profile" == *wayland ]]; then
    # Prepare the actual Ubuntu GNOME session and portals with a bounded
    # package set; the desktop application metapackage pulls in hundreds of
    # printer/scanner/office packages unrelated to this virtual QA session.
    install_packages gnome-shell ubuntu-session gnome-settings-daemon gnome-control-center yaru-theme-gnome-shell \
      xdg-desktop-portal xdg-desktop-portal-gnome xdg-desktop-portal-gtk \
      pipewire wireplumber wayland-utils wl-clipboard fuse3 \
      fcitx5 fcitx5-frontend-gtk3 fcitx5-chinese-addons \
      xwayland xclip imagemagick
  else
    install_packages xvfb xauth openbox xcompmgr wmctrl xdotool x11-utils \
      x11-xserver-utils libxtst6 xclip imagemagick fcitx5 fcitx5-frontend-gtk3 fcitx5-chinese-addons
    if [[ "$profile" == ubuntu-24.04-xvfb ]]; then
      install_packages pcmanfm-qt xdg-utils
    fi
    if [[ ",${QA_CAPABILITIES:-}," == *,dual-display,* ]]; then
      install_packages xserver-xorg-core xserver-xorg-video-dummy
      if [[ "$profile" == ubuntu-22.04-* ]]; then
        # Jammy's dummy 0.3.8 exposes only the legacy "default" output. Build
        # the RandR-capable driver against Jammy's own Xorg ABI for two CRTCs.
        install_packages build-essential pkg-config xserver-xorg-dev xorg-sgml-doctools
        dummy_work="$(mktemp -d "${RUNNER_TEMP:-/tmp}/qa-xorg-dummy-XXXXXX")"
        trap 'rm -rf "$dummy_work"' EXIT
        curl --fail --location --retry 3 \
          https://www.x.org/releases/individual/driver/xf86-video-dummy-0.4.1.tar.xz \
          --output "$dummy_work/dummy.tar.xz"
        echo "351920a7fd0f759a3ac972a5999b3ffed46f07fb52a99f319bfb5b6a59d3dfaf  $dummy_work/dummy.tar.xz" | sha256sum --check
        tar -xJf "$dummy_work/dummy.tar.xz" -C "$dummy_work" --strip-components=1
        (cd "$dummy_work" && ./configure --with-xorg-module-dir=/usr/lib/xorg/modules && make -j2)
        sudo make -C "$dummy_work" install
        rm -rf "$dummy_work"
        trap - EXIT
      fi
    fi
    if [[ "$profile" == ubuntu-22.04-* ]]; then
      install_packages lxqt-core
    fi
    if [[ "$profile" == ubuntu-22.04-vnc ]]; then
      install_packages tigervnc-standalone-server tigervnc-tools
      if [[ ",${QA_CAPABILITIES:-}," == *,dual-display,* ]]; then
        install_packages tigervnc-scraping-server
      fi
    fi
  fi

  if [[ ",${QA_CAPABILITIES:-}," == *",audio,"* ]]; then
    pipewire_alsa_package=pipewire-alsa
    if [[ "$profile" == ubuntu-22.04-* ]]; then
      # Jammy bundles its ALSA plugin in the audio client libraries package.
      pipewire_alsa_package=pipewire-audio-client-libraries
    fi
    install_packages pipewire wireplumber pipewire-pulse "$pipewire_alsa_package" pulseaudio-utils
    if [[ "$profile" == ubuntu-22.04-* ]]; then
      # Jammy ships this default route as an example; cpal's ALSA output must
      # reach the fixture's PipeWire null sink on a runner without sound hardware.
      sudo install -m 644 /usr/share/doc/pipewire/examples/alsa.conf.d/99-pipewire-default.conf \
        /etc/alsa/conf.d/99-pipewire-default.conf
    fi
  fi

else
  install_packages lld
fi # execution-only desktop and audio services

# pipewire-rs v0_3_49 needs pw_buffer.requested, absent in Jammy's headers.
# Match the release build's 1.0.9 overlay, without editing release.yml or
# changing the glibc baseline. This is for QA compilation/runtime only.
if [[ "$profile" == ubuntu-22.04-* ]]; then
  pipewire_cache="$HOME/.cache/taomni-qa/pipewire"
  if [[ ! -f "$pipewire_cache/complete" ]]; then
    install_packages meson ninja-build pkg-config
    pipewire_work="$(mktemp -d "${RUNNER_TEMP:-/tmp}/qa-pipewire-XXXXXX")"
    trap 'rm -rf "$pipewire_work"' EXIT
    curl --fail --location --retry 3 \
      https://github.com/PipeWire/pipewire/archive/refs/tags/1.0.9.tar.gz \
      --output "$pipewire_work/pipewire.tar.gz"
    echo "a295b3856bc7f55f70be5273f6bad4410cc7893f9ae376f0c04c64357ff824ce  $pipewire_work/pipewire.tar.gz" | sha256sum --check
    tar -xzf "$pipewire_work/pipewire.tar.gz" -C "$pipewire_work" --strip-components=1
    meson setup "$pipewire_work/build" "$pipewire_work" --prefix=/usr/local --buildtype=release \
      -Ddocs=disabled -Dman=disabled -Dtests=disabled -Dexamples=disabled \
      -Dinstalled_tests=disabled -Dsession-managers=[] -Dsystemd=disabled \
      -Dselinux=disabled -Dpipewire-alsa=disabled -Dpipewire-jack=disabled \
      -Dpipewire-v4l2=disabled -Djack=disabled -Dbluez5=disabled -Dffmpeg=disabled \
      -Dlibcamera=disabled -Droc=disabled -Dlv2=disabled -Dsdl2=disabled \
      -Dsndfile=disabled -Dlibpulse=disabled -Davahi=disabled -Decho-cancel-webrtc=disabled \
      -Dgstreamer=disabled -Dreadline=disabled -Draop=disabled -Dgsettings=disabled \
      -Dlibcanberra=disabled -Dflatpak=disabled -Drlimits-install=false
    meson compile -C "$pipewire_work/build"
    mkdir -p "$pipewire_cache"
    DESTDIR="$pipewire_cache" meson install -C "$pipewire_work/build"
    touch "$pipewire_cache/complete"
  fi
  sudo cp -a "$pipewire_cache/usr/local/." /usr/local/
  sudo ldconfig
  {
    echo "PKG_CONFIG_PATH=/usr/local/lib/x86_64-linux-gnu/pkgconfig:/usr/local/lib/pkgconfig:${PKG_CONFIG_PATH:-}"
    echo "LIBRARY_PATH=/usr/local/lib/x86_64-linux-gnu:/usr/local/lib:${LIBRARY_PATH:-}"
    echo "LD_LIBRARY_PATH=/usr/local/lib/x86_64-linux-gnu:/usr/local/lib:${LD_LIBRARY_PATH:-}"
  } >> "$GITHUB_ENV"
fi
