# Asterinas Development Docker Images

Asterinas development Docker images are provided to facilitate developing and
testing the Asterinas project. These images can be found in the
[ldosproject](https://hub.docker.com/u/ldosproject) organization
on DockerHub.

## Docker Image Dependencies

The images are built in the following order, with each image based on the
preceding one:

```text
ldosproject/osdk -> ldosproject/nix -> ldosproject/asterinas
```

<<<<<<< HEAD
`ldosproject/osdk` contains tools for building OSDK itself and developing
OSDK-based kernels. The later images add, respectively, Nix tooling and cached
Nix packages (`ldosproject/nix`), and Asterinas kernel-specific development
tools (`ldosproject/asterinas`).
||||||| 419483529
`asterinas/osdk-dev` contains tools for building OSDK itself and developing
OSDK-based kernels. The later images add, respectively, Nix tooling and cached
Nix packages, Asterinas kernel-specific development tools, and agent tooling.
=======
`asterinas/osdk-dev` contains tools for building OSDK itself and developing
OSDK-based kernels, including Nix (with flakes enabled, without channels) and
the QEMU built from the flake.
The later Docker images add, respectively, Nix utilities with a pinned
`<nixpkgs>` path and prebuilt test packages, Asterinas kernel-specific
development tools, and agent tooling.
>>>>>>> 2912c53908ad0e910fa7659f3b4ba1cc6b1a2d0e

## Building Docker Images

Asterinas development Docker image is based on an OSDK development Docker image.
To build an Asterinas development Docker image and test it on your local
machine, navigate to the root directory of the Asterinas source code tree and
execute the following command:

```bash
cd <asterinas dir>
# Build Docker image
docker buildx build \
    -f tools/dev_env/docker/kernel-dev/Dockerfile \
    --platform linux/amd64,linux/arm64 \
    --build-arg ASTER_RUST_VERSION=$(grep "channel" rust-toolchain.toml | awk -F '"' '{print $2}') \
    --build-arg BASE_VERSION=$(cat DOCKER_IMAGE_VERSION) \
    -t ldosproject/asterinas:$(cat DOCKER_IMAGE_VERSION) \
    .
```

## Tagging and Uploading Docker Images

The Docker images are tagged according to the version specified in the
`DOCKER_IMAGE_VERSION` file at the project root. Check out the
[version bump](https://asterinas.github.io/book/to-contribute/version-bump.html)
documentation on how new versions of the Docker images are released.
