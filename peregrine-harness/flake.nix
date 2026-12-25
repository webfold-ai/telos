# Webfold coding-agent build layer (Orca item 217). The reasons are in nix/README.md.
#
#   nix build .#peregrine                 the `peregrine` CLI: the Rust package at the repository root.
#                                         One package (`--locked -p peregrine`), never the workspace.
#   nix build .#coding-agent-image        the Webfold coding-agent image: an Alpine base layer with the Nix-built
#                                         closure of `peregrine` copied in, as a docker archive (`docker load`)
#   nix build .#coding-agent-image-layout the same image as an OCI layout; index.json carries the manifest digest
#                                         that a registry will serve
#   nix build .#peregrine-sbom            CycloneDX SBOM of the resolved dependency graph
#   nix build .#agents-api-image         BLOCKED (named, skippable): the agents-api daemon cannot be fetched in the
#                                        Nix sandbox (private Git dependencies, no cargoVendorDir); building it
#                                        fails with the measured fetch error. See nix/README.md.
#   nix build .#checks.x86_64-linux.peregrine-<gate>
#                                         fmt | clippy | test | doc | deny | audit: one derivation per gate
#
# The build layer is caretaker-nix (webfold-ai/caretaker, nix/, pinned by the revision below): it locks Crane,
# rust-overlay, nixpkgs and the advisory database in its own flake.lock and defines the gates once for every
# repository, so this repository builds with the same compiler, the same gates and the same image rules as every
# other Webfold service. This file declares the inputs and calls it; it re-implements none of Crane.
#
# Git dependencies are flake inputs. Vendoring never touches the network and never holds a credential: every git
# source Cargo.lock names is an input pinned by rev and narHash, and the build layer refuses a source that has no
# input or an input pinned at another revision. `python3 nix/gen-git-inputs.py Cargo.lock` prints both blocks
# below (the inputs, and the gitInputs entries); paste them back, run `nixfmt-rfc-style flake.nix` and
# `nix flake lock` whenever Cargo.lock changes. The one entry after the generated block (guardfold) is
# hand-written; keep it. flake.lock is reviewed like Cargo.lock.
#
# The compiler is a released stable toolchain, not the nightly that rust-toolchain.toml names for development: a
# nightly is not reproducible by version alone, which is why the build layer refuses one (caretaker
# nix/lib/toolchain.nix). `rustChannel` is the release the package was measured to compile with (nix/README.md).
{
  description = "peregrine-harness: the peregrine CLI built with caretaker-nix (Crane) and the Webfold coding-agent image";

  inputs = {
    # caretaker-nix, default-branch head of 2026-12-08 (merge of PR #89).
    tas-nix.url = "git+https://github.com/webfold-ai/caretaker?dir=nix&rev=e711c2087c614a3439c7a81d7f09a3b5b4b1c9d7&shallow=1";

    modelfold-33f6da4f = {
      url = "git+https://github.com/webfold-ai/modelfold?rev=33f6da4feb3f041aef1caed4f87711e453595c5f&shallow=1";
      flake = false;
    };
    relayfold-afed0355 = {
      url = "git+https://github.com/webfold-ai/relayfold?rev=afed0355a5b51777b085473a29720d35ecdf671d&shallow=1";
      flake = false;
    };
    verdict-e37dee48 = {
      url = "git+https://github.com/webfold-ai/verdict?rev=e37dee4843c4feebfbfb89712f6212b1b0bf5e5f&shallow=1";
      flake = false;
    };
    proptest-3dca198a = {
      url = "git+https://github.com/proptest-rs/proptest?rev=3dca198a8fef1b32e3a66f1e1897c955b4dc5b5b&shallow=1";
      flake = false;
    };
    aim-db1826fc = {
      url = "git+https://github.com/webfold-ai/aim?rev=db1826fc0986f0f6f7dac582674ce631dcc3934b&shallow=1";
      flake = false;
    };
    apeiron-09aa02b0 = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=09aa02b05825899556988cc29a3ce291b38798d6&shallow=1";
      flake = false;
    };
    apeiron-1c3d4a1d = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=1c3d4a1da565cde409f6f3cb343086aa6853eb9c&shallow=1";
      flake = false;
    };
    apeiron-85b404b8 = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc&shallow=1";
      flake = false;
    };
    apeiron-d0eda322 = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=d0eda3226193542949306f767d7280404921546f&shallow=1";
      flake = false;
    };
    apeiron-e8dab3e1 = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=e8dab3e1db6aa171c1981f75c59e46cfbc0e513a&shallow=1";
      flake = false;
    };
    caretaker-761986e8 = {
      url = "git+https://github.com/webfold-ai/caretaker?rev=761986e8150ae2df4b3084c67b66fcd32cb3e705&shallow=1";
      flake = false;
    };
    guardfold-1c40b98f = {
      url = "git+https://github.com/webfold-ai/guardfold?rev=1c40b98fd1cceae7b94696feb56eda70c29ee365&shallow=1";
      flake = false;
    };
    guardfold-22a20604 = {
      url = "git+https://github.com/webfold-ai/guardfold?rev=22a206048dc7b76c0bec5b3bce9ebb343a61d624&shallow=1";
      flake = false;
    };
    guardfold-9f23aeab = {
      url = "git+https://github.com/webfold-ai/guardfold?rev=9f23aeab50e909609b68a1167ad2544b69b1e38d&shallow=1";
      flake = false;
    };
    iotadb-a5392c15 = {
      url = "git+https://github.com/webfold-ai/iotadb?rev=a5392c151af13e6dc3e8086d11ceab0440604987&shallow=1";
      flake = false;
    };
    iotadb-d3b82148 = {
      url = "git+https://github.com/webfold-ai/iotadb?rev=d3b8214895e55d2e802be27a9a1aabf293271fb7&shallow=1";
      flake = false;
    };
    modelfold-1c19cc8c = {
      url = "git+https://github.com/webfold-ai/modelfold?rev=1c19cc8c98b48834e72b325c8a172543190d6ad6&shallow=1";
      flake = false;
    };
    modelfold-88a8c7f2 = {
      url = "git+https://github.com/webfold-ai/modelfold?rev=88a8c7f21f8f8d0e7034f0fdbb229ba597044900&shallow=1";
      flake = false;
    };
    talon-05fec3b2 = {
      url = "git+https://github.com/webfold-ai/talon?rev=05fec3b239f228ff450f2a6ab43afd66511dbe5c&shallow=1";
      flake = false;
    };
    servelet-098a5942 = {
      url = "git+https://github.com/webfold-ai/servelet?rev=098a59421f3351866c1057a7e469cdd36076be8c&shallow=1";
      flake = false;
    };
    talon-fad2caeb = {
      url = "git+https://github.com/webfold-ai/talon?rev=fad2caebd1d0babc93ed4e301f82a58ac81a06aa&shallow=1";
      flake = false;
    };
    telos-3911c213 = {
      url = "git+https://github.com/webfold-ai/telos?rev=3911c213041367067af9d276fc867236f96d2e2a&shallow=1";
      flake = false;
    };
    telos-3be0964f = {
      url = "git+https://github.com/webfold-ai/telos?rev=3be0964f0a7f67e5ab3d32263f85756c09db122b&shallow=1";
      flake = false;
    };
    telos-5cd081e3 = {
      url = "git+https://github.com/webfold-ai/telos?rev=5cd081e3cfd2717899a9e54a8a0287425d3eaed7&shallow=1";
      flake = false;
    };
    terredactal-b9ec6403 = {
      url = "git+https://github.com/webfold-ai/terredactal?rev=b9ec6403f0b2a8a18a170f82af8bee12bfb35b55&shallow=1";
      flake = false;
    };
    tokenizer-51310524 = {
      url = "git+https://github.com/webfold-ai/tokenizer?rev=51310524325a057c933d532ffe77129558dfe5d0&shallow=1";
      flake = false;
    };
    tokenizer-e54d20eb = {
      url = "git+https://github.com/webfold-ai/tokenizer?rev=e54d20eb33c23655da166ff2cc28331ed60ba43b&shallow=1";
      flake = false;
    };
    transcode-86f18808 = {
      url = "git+https://github.com/webfold-ai/transcode?rev=86f18808c43789c8c43f87f7f01f040318146e06&shallow=1";
      flake = false;
    };
    transcode-f855e421 = {
      url = "git+https://github.com/webfold-ai/transcode?rev=f855e4217105863354f58c1d1c840685fff6e44b&shallow=1";
      flake = false;
    };
    transport-52d413a6 = {
      url = "git+https://github.com/webfold-ai/transport?rev=52d413a66305ca17d81061c67e8acb85e87df059&shallow=1";
      flake = false;
    };
    transport-74e3ce1b = {
      url = "git+https://github.com/webfold-ai/transport?rev=74e3ce1beb2988cb4ddf20c20a501e73e83bd9e4&shallow=1";
      flake = false;
    };
    wirefold-28d87579 = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=28d875794d4541eb952d23984be411348dc3f1c0&shallow=1";
      flake = false;
    };
    wirefold-98df8bfb = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=98df8bfb8051fb24ca43ce3ddc446641684ef8f9&shallow=1";
      flake = false;
    };
    wirefold-ba9a7128 = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=ba9a71284844cd1a7f14ae3b7105ad972aaa9e07&shallow=1";
      flake = false;
    };
    wirefold-fdbad94b = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=fdbad94b2ae9fbd9a03e5ade29fbc83529f7609f&shallow=1";
      flake = false;
    };
    font-kit-94b0f281 = {
      url = "git+https://github.com/zed-industries/font-kit?rev=94b0f28166665e8fd2f53ff6d268a14955c82269&shallow=1";
      flake = false;
    };
    scap-4afea48c = {
      url = "git+https://github.com/zed-industries/scap?rev=4afea48c3b002197176fb19cd0f9b180dd36eaac&shallow=1";
      flake = false;
    };
    xim-rs-16f35a2c = {
      url = "git+https://github.com/zed-industries/xim-rs?rev=16f35a2c881b815a2b6cdfd6687988e84f8447d8&shallow=1";
      flake = false;
    };
    gpui-component-103f13da = {
      url = "git+https://github.com/zeronsh/gpui-component?rev=103f13da91ff2c7c52941bdc2b1910f29716dc19&shallow=1";
      flake = false;
    };
    zui-18a89af0 = {
      url = "git+https://github.com/zeronsh/zui?rev=18a89af04cfe079d55275b111ac349d5640d9cda&shallow=1";
      flake = false;
    };
  };

  outputs =
    { self, tas-nix, ... }@inputs:
    let
      # One nixpkgs for the whole build: the one caretaker-nix locks.
      pkgs = tas-nix.inputs.nixpkgs.legacyPackages.x86_64-linux;
      # The root manifest is both the workspace and the `peregrine` package.
      version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
      # Names the image tag and one label, nothing else. The short commit when nix sees a final lock; a short
      # hash of the source tree's narHash (`tree-…`) otherwise: nix 2.35.6 hands the outputs a `self` without a
      # revision whenever the lock is not final, which includes any `--override-input` (nix/README.md). The
      # narHash is base64, which a tag may not carry, hence the re-hash into base32.
      revision =
        self.shortRev or self.dirtyShortRev
          or ("tree-" + builtins.substring 0 8 (builtins.hashString "sha256" self.narHash));

      # One pinned revision does not unpack as it stands. guardfold 9f23aeab lists `benches/jev-as-judge` in its
      # workspace, and that bench depends on `../../../modelfold`: a sibling checkout that is not a pinned input.
      # The build layer unpacks a git input by loading every workspace in it (crane,
      # lib/downloadCargoPackageFromGit.nix); a workspace that does not load yields no crate at all, so the
      # dependency build stops at "no matching package named `guardfold` found". The bench is not in the
      # dependency graph, so the copy the build vendors from drops it. The `rev` marker stays, so the build
      # layer's revision check still applies (the device of caretaker-nix's zentinel example,
      # nix/examples/zentinel/flake.nix).
      guardfoldVendoringCopy =
        (pkgs.runCommand "guardfold-9f23aeab-vendoring-copy" { } ''
          cp -r --no-preserve=mode,ownership ${inputs.guardfold-9f23aeab} $out
          chmod -R u+w $out
          find "$out/benches" -mindepth 1 -delete && rmdir "$out/benches"
          sed -i -e 's|"[^"]*jev-as-judge",\{0,1\}||' "$out/Cargo.toml"
        '')
        // {
          inherit (inputs.guardfold-9f23aeab) rev;
        };

      built = tas-nix.lib.mkRustFlake {
        name = "peregrine";
        src = ./.;
        bins.peregrine = { };
        cargoExtraArgs = "--locked -p peregrine";
        rustChannel = "1.97.0";
        # Every git source Cargo.lock names (the generated entries), then the one exception after them.
        gitInputs = ({
          "https://github.com/Ptyktos/modelfold#33f6da4feb3f041aef1caed4f87711e453595c5f" =
            inputs.modelfold-33f6da4f;
          "https://github.com/Ptyktos/relayfold#afed0355a5b51777b085473a29720d35ecdf671d" =
            inputs.relayfold-afed0355;
          "https://github.com/Ptyktos/verdict#e37dee4843c4feebfbfb89712f6212b1b0bf5e5f" =
            inputs.verdict-e37dee48;
          "https://github.com/proptest-rs/proptest#3dca198a8fef1b32e3a66f1e1897c955b4dc5b5b" =
            inputs.proptest-3dca198a;
          "https://github.com/webfold-ai/aim#db1826fc0986f0f6f7dac582674ce631dcc3934b" = inputs.aim-db1826fc;
          "https://github.com/webfold-ai/apeiron#09aa02b05825899556988cc29a3ce291b38798d6" =
            inputs.apeiron-09aa02b0;
          "https://github.com/webfold-ai/apeiron#1c3d4a1da565cde409f6f3cb343086aa6853eb9c" =
            inputs.apeiron-1c3d4a1d;
          "https://github.com/webfold-ai/apeiron#85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc" =
            inputs.apeiron-85b404b8;
          "https://github.com/webfold-ai/apeiron#d0eda3226193542949306f767d7280404921546f" =
            inputs.apeiron-d0eda322;
          "https://github.com/webfold-ai/apeiron#e8dab3e1db6aa171c1981f75c59e46cfbc0e513a" =
            inputs.apeiron-e8dab3e1;
          "https://github.com/webfold-ai/caretaker#761986e8150ae2df4b3084c67b66fcd32cb3e705" =
            inputs.caretaker-761986e8;
          "https://github.com/webfold-ai/guardfold#1c40b98fd1cceae7b94696feb56eda70c29ee365" =
            inputs.guardfold-1c40b98f;
          "https://github.com/webfold-ai/guardfold#22a206048dc7b76c0bec5b3bce9ebb343a61d624" =
            inputs.guardfold-22a20604;
          "https://github.com/webfold-ai/guardfold#9f23aeab50e909609b68a1167ad2544b69b1e38d" =
            inputs.guardfold-9f23aeab;
          "https://github.com/webfold-ai/iotadb#a5392c151af13e6dc3e8086d11ceab0440604987" =
            inputs.iotadb-a5392c15;
          "https://github.com/webfold-ai/iotadb#d3b8214895e55d2e802be27a9a1aabf293271fb7" =
            inputs.iotadb-d3b82148;
          "https://github.com/webfold-ai/modelfold#1c19cc8c98b48834e72b325c8a172543190d6ad6" =
            inputs.modelfold-1c19cc8c;
          "https://github.com/webfold-ai/modelfold#88a8c7f21f8f8d0e7034f0fdbb229ba597044900" =
            inputs.modelfold-88a8c7f2;
          "https://github.com/webfold-ai/talon#05fec3b239f228ff450f2a6ab43afd66511dbe5c" =
            inputs.talon-05fec3b2;
          "https://github.com/webfold-ai/servelet#098a59421f3351866c1057a7e469cdd36076be8c" =
            inputs.servelet-098a5942;
          "https://github.com/webfold-ai/talon#fad2caebd1d0babc93ed4e301f82a58ac81a06aa" =
            inputs.talon-fad2caeb;
          "https://github.com/webfold-ai/telos#3911c213041367067af9d276fc867236f96d2e2a" =
            inputs.telos-3911c213;
          "https://github.com/webfold-ai/telos#3be0964f0a7f67e5ab3d32263f85756c09db122b" =
            inputs.telos-3be0964f;
          "https://github.com/webfold-ai/telos#5cd081e3cfd2717899a9e54a8a0287425d3eaed7" =
            inputs.telos-5cd081e3;
          "https://github.com/webfold-ai/terredactal#b9ec6403f0b2a8a18a170f82af8bee12bfb35b55" =
            inputs.terredactal-b9ec6403;
          "https://github.com/webfold-ai/tokenizer#51310524325a057c933d532ffe77129558dfe5d0" =
            inputs.tokenizer-51310524;
          "https://github.com/webfold-ai/tokenizer#e54d20eb33c23655da166ff2cc28331ed60ba43b" =
            inputs.tokenizer-e54d20eb;
          "https://github.com/webfold-ai/transcode#86f18808c43789c8c43f87f7f01f040318146e06" =
            inputs.transcode-86f18808;
          "https://github.com/webfold-ai/transcode#f855e4217105863354f58c1d1c840685fff6e44b" =
            inputs.transcode-f855e421;
          "https://github.com/webfold-ai/transport#52d413a66305ca17d81061c67e8acb85e87df059" =
            inputs.transport-52d413a6;
          "https://github.com/webfold-ai/transport#74e3ce1beb2988cb4ddf20c20a501e73e83bd9e4" =
            inputs.transport-74e3ce1b;
          "https://github.com/webfold-ai/wirefold#28d875794d4541eb952d23984be411348dc3f1c0" =
            inputs.wirefold-28d87579;
          "https://github.com/webfold-ai/wirefold#98df8bfb8051fb24ca43ce3ddc446641684ef8f9" =
            inputs.wirefold-98df8bfb;
          "https://github.com/webfold-ai/wirefold#ba9a71284844cd1a7f14ae3b7105ad972aaa9e07" =
            inputs.wirefold-ba9a7128;
          "https://github.com/webfold-ai/wirefold#fdbad94b2ae9fbd9a03e5ade29fbc83529f7609f" =
            inputs.wirefold-fdbad94b;
          "https://github.com/zed-industries/font-kit#94b0f28166665e8fd2f53ff6d268a14955c82269" =
            inputs.font-kit-94b0f281;
          "https://github.com/zed-industries/scap#4afea48c3b002197176fb19cd0f9b180dd36eaac" =
            inputs.scap-4afea48c;
          "https://github.com/zed-industries/xim-rs#16f35a2c881b815a2b6cdfd6687988e84f8447d8" =
            inputs.xim-rs-16f35a2c;
          "https://github.com/zeronsh/gpui-component#103f13da91ff2c7c52941bdc2b1910f29716dc19" =
            inputs.gpui-component-103f13da;
          "https://github.com/zeronsh/zui#18a89af04cfe079d55275b111ac349d5640d9cda" = inputs.zui-18a89af0;
        })
        // {
          "https://github.com/webfold-ai/guardfold#9f23aeab50e909609b68a1167ad2544b69b1e38d" =
            guardfoldVendoringCopy;
        };
      };

      # The official Alpine image for linux/amd64, by digest (tag 3.24; the multi-architecture index is
      # sha256:f59abe656b692d901e184be3445e084786602108599d2a51d229c0f5a48c71bf). The digest pins the content;
      # `sha256` is only the Nix hash of the pulled archive.
      alpine = pkgs.dockerTools.pullImage {
        imageName = "alpine";
        finalImageTag = "3.24";
        imageDigest = "sha256:0f49f331d9212aff11b932863be4eb01cdf962969aa86dab7d1ee21ac6f5f52b";
        sha256 = "sha256-XLpIV3xAmdny3N20YvVQT/gG+dI+Y3XgDfoA9cQaouM=";
        os = "linux";
        arch = "x86_64";
      };

      image = pkgs.dockerTools.buildLayeredImage {
        name = "webfold-coding-agent";
        tag = "${version}-${revision}";
        fromImage = alpine;
        contents = [ built.packages.x86_64-linux.peregrine ];
        maxLayers = 8;
        # `created` stays at the epoch (the default), so the bytes depend on the inputs alone.
        config = {
          Entrypoint = [ "/bin/peregrine" ];
          Cmd = [ "help" ];
          Labels = {
            "org.opencontainers.image.title" = "webfold-coding-agent";
            "org.opencontainers.image.description" = "Webfold coding agent: the peregrine CLI on Alpine";
            "org.opencontainers.image.source" = "https://github.com/webfold-ai/peregrine-harness";
            "org.opencontainers.image.revision" = revision;
            "org.opencontainers.image.version" = version;
            "org.opencontainers.image.licenses" = "Apache-2.0";
            "org.opencontainers.image.base.name" = "docker.io/library/alpine:3.24";
            "org.opencontainers.image.base.digest" = alpine.imageDigest;
          };
        };
      };

      # The same image as an OCI layout. skopeo converts the docker archive without changing the manifest it will
      # upload, so the digest in index.json is the one a registry serves after a push from this layout.
      imageLayout =
        pkgs.runCommand "webfold-coding-agent-${image.imageTag}-oci-layout"
          { nativeBuildInputs = [ pkgs.skopeo ]; }
          ''
            mkdir -p $out scratch
            # skopeo spools the archive into a temp dir; the sandbox has no /var/tmp.
            skopeo --tmpdir "$PWD/scratch" --insecure-policy copy docker-archive:${image} oci:$out:${image.imageTag}
          '';
    in
    built
    // {
      packages = built.packages // {
        x86_64-linux = built.packages.x86_64-linux // {
          coding-agent-image = image;
          coding-agent-image-layout = imageLayout;
          # Named, skippable second layer: the agents-api daemon in the same image. BLOCKED. peregrine-agent-api's
          # service/nix/package.nix needs an approved `cargoVendorDir` for its private Git dependencies, and the Nix
          # sandbox holds no credential. Measured on the build box (2026-12-09):
          #   $ GIT_TERMINAL_PROMPT=0 git ls-remote https://github.com/webfold-ai/peregrine-agent-api
          #   fatal: could not read Username for 'https://github.com': terminal prompts disabled
          # Building this attribute reproduces that error instead of pretending a half-image. The coding-agent
          # image above does not depend on it.
          agents-api-image = pkgs.runCommand "agents-api-image-BLOCKED" { } ''
            echo "agents-api-image: BLOCKED, not built." >&2
            echo "peregrine-agent-api/service/nix/package.nix needs an approved cargoVendorDir for private Git deps." >&2
            echo "fatal: could not read Username for 'https://github.com': terminal prompts disabled" >&2
            exit 1
          '';
        };
      };
    };
}
