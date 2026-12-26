# syntax=docker/dockerfile:1.7

FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive
ENV RUSTUP_HOME=/usr/local/rustup
ENV CARGO_HOME=/usr/local/cargo
ENV PATH="/opt/bdd-venv/bin:/usr/local/cargo/bin:${PATH}"

RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        clang \
        cmake \
        curl \
        dbus-x11 \
        dunst \
        ffmpeg \
        fontconfig \
        fonts-dejavu-core \
        fonts-liberation \
        fonts-noto-core \
        git \
        libasound2-dev \
        libclang-dev \
        libdbus-1-dev \
        libfontconfig1-dev \
        libgbm1 \
        libgl1 \
        libglx-mesa0 \
        libpipewire-0.3-dev \
        libspa-0.2-dev \
        libssl-dev \
        libvulkan-dev \
        libvulkan1 \
        libwayland-dev \
        libx11-dev \
        libxcb-randr0-dev \
        libxcb-res0-dev \
        libxcb-shape0-dev \
        libxcb-shm0-dev \
        libxcb-xfixes0-dev \
        libxcb1-dev \
        libxkbcommon-dev \
        libxkbcommon-x11-dev \
        mesa-vulkan-drivers \
        openbox \
        pkg-config \
        procps \
        python3 \
        python3-pip \
        python3-venv \
        vulkan-tools \
        wmctrl \
        x11-utils \
        xclip \
        xdotool \
        xvfb \
    && rm -rf /var/lib/apt/lists/* \
    && fc-cache -f

# Install exact Rust toolchain matching rust-toolchain.toml (1.100.1).
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --no-modify-path --profile minimal --default-toolchain 1.100.1 \
    && rustup component add rustfmt clippy \
    && rustc --version \
    && cargo --version

# Pre-create Python BDD virtualenv so runs require zero network access.
RUN python3 -m venv /opt/bdd-venv \
    && /opt/bdd-venv/bin/pip install --no-cache-dir --upgrade pip \
    && /opt/bdd-venv/bin/pip install --no-cache-dir \
        "behave>=1.2.6" \
        "requests>=2.32" \
        "Pillow>=10.0" \
        "ruff>=0.9"

COPY dunst/ /etc/dunst/
COPY openbox-rc.xml /etc/xdg/openbox/rc.xml
COPY xvfb-run-bdd.sh /usr/local/bin/xvfb-run-bdd.sh

RUN chmod 0755 /etc/dunst/record-notification.sh /usr/local/bin/xvfb-run-bdd.sh \
    && mkdir -p /usr/share/dbus-1/services \
    && printf '[D-BUS Service]\nName=org.freedesktop.Notifications\nExec=/usr/bin/dunst -conf /etc/dunst/dunstrc\n' \
        > /usr/share/dbus-1/services/org.freedesktop.Notifications.service

ENV DISPLAY=:99
ENV XDG_RUNTIME_DIR=/tmp/draki-runtime
ENV LIBGL_ALWAYS_SOFTWARE=1

WORKDIR /workspace
ENTRYPOINT ["/usr/local/bin/xvfb-run-bdd.sh"]
