#!/bin/bash
set -euo pipefail

bin=${1:?Select a tools output directory.}
mkdir -p "$bin"

fetch() {
    local url=$1 digest=$2 destination=$3
    if [[ -f "$destination" ]] && printf '%s  %s\n' "$digest" "$destination" | shasum -a 256 -c --status; then
        return
    fi
    curl --fail --silent --show-error --location --retry 2 --output "$destination.partial" "$url"
    printf '%s  %s\n' "$digest" "$destination.partial" | shasum -a 256 -c
    mv "$destination.partial" "$destination"
}

case "$(uname -s):$(uname -m)" in
    Darwin:arm64)
        buf_platform=Darwin-arm64
        buf_digest=9de3c464c9e9cb3b7c4d3ea0f155fb75545f83922101f120386ccf89e014b4e2
        protoc_platform=osx-aarch_64
        protoc_digest=7084c6482e3bb416a33fe2162ba566711773b842e6953bf6cb181647b9ef57c0
        oasdiff_platform=darwin_all
        oasdiff_digest=2aab1d33f3b9f9c28cd6c1977f63b1aa43ba83f9ab94887f3097fcac152d20a1
        ;;
    Linux:aarch64)
        buf_platform=Linux-aarch64
        buf_digest=1e609f8578f845d9110b586585336ea3efd182afae0cf7d0529ac9a8c1e8be08
        protoc_platform=linux-aarch_64
        protoc_digest=2b0fcf9b2c32cbadccc0eb7a88b841fffecd4a06fc80acdba2b5be45e815c38a
        oasdiff_platform=linux_arm64
        oasdiff_digest=6a7394ec7129ccfbfcf4837db8426198b79e933341a96adf53b0f33498846b45
        ;;
    Linux:x86_64)
        buf_platform=Linux-x86_64
        buf_digest=61c256d585357493a803016a6cb7abe5b3211fc7bee01cda2e94d59302381fd2
        protoc_platform=linux-x86_64
        protoc_digest=24e58fb231d50306ee28491f33a170301e99540f7e29ca461e0e80fd1239f8d1
        oasdiff_platform=linux_amd64
        oasdiff_digest=97f1052365f74e6fd6f4d8fa108606e09391aebb8ecbf3b5e7a4059d54327224
        ;;
    *) printf '%s\n' 'No contract tool binaries for this host.' >&2; exit 3 ;;
esac

fetch "https://github.com/bufbuild/buf/releases/download/v1.60.0/buf-$buf_platform" "$buf_digest" "$bin/buf"
fetch "https://github.com/protocolbuffers/protobuf/releases/download/v33.5/protoc-33.5-$protoc_platform.zip" "$protoc_digest" "$bin/protoc.zip"
fetch "https://github.com/oasdiff/oasdiff/releases/download/v1.11.7/oasdiff_1.11.7_$oasdiff_platform.tar.gz" "$oasdiff_digest" "$bin/oasdiff.tar.gz"
unzip -p "$bin/protoc.zip" bin/protoc > "$bin/protoc"
tar xOf "$bin/oasdiff.tar.gz" oasdiff > "$bin/oasdiff"
chmod 700 "$bin/buf" "$bin/protoc" "$bin/oasdiff"
