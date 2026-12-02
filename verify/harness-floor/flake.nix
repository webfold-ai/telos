{
  description = "111: immutable original-workspace Telos and separate wizard qualification";

  inputs = {
    caretaker.url = "git+https://github.com/webfold-ai/caretaker?dir=nix&rev=00f424e4dc959a073f1e1781b65106bddcfd0f60";
    telos-source = {
      url = "git+https://github.com/webfold-ai/telos?rev=5774d9e111f110add31590831510fd8c8cebfa8d";
      flake = false;
    };
    wizard-source = {
      url = "git+https://github.com/webfold-ai/webfold-wizard?rev=e2791904bf8e6618dfb05b6555ee892d7bf8883e";
      flake = false;
    };
    # Flat declarations of ORIGINAL Cargo.lock git sources, not a dependency
    # resolver/projection. Caretaker validates URL+rev against the untouched lock.
    ptyktos-aim = { url = "git+https://github.com/Ptyktos/aim?rev=1ab27ad9bfe8b25d95beec8a11da32813e6a709f"; flake = false; };
    ptyktos-guardfold = { url = "git+https://github.com/Ptyktos/guardfold?rev=d3bf29df5d9f63056cb11ab866be73c80f5115f4"; flake = false; };
    ptyktos-modelfold = { url = "git+https://github.com/Ptyktos/modelfold?rev=88a8c7f21f8f8d0e7034f0fdbb229ba597044900"; flake = false; };
    ptyktos-pii = { url = "git+https://github.com/Ptyktos/pii-svc?rev=31d8de86b68c7c6affa942208107fb3a69695a4b"; flake = false; };
    ptyktos-relayfold = { url = "git+https://github.com/Ptyktos/relayfold?rev=afed0355a5b51777b085473a29720d35ecdf671d"; flake = false; };
    ptyktos-sangsec = { url = "git+https://github.com/Ptyktos/sangsec?rev=fad2caebd1d0babc93ed4e301f82a58ac81a06aa"; flake = false; };
    ptyktos-servelet = { url = "git+https://github.com/Ptyktos/servelet?rev=fbaaaadc2d64236f8f2f3079bd9fde2dbd4a52bb"; flake = false; };
    ptyktos-transport = { url = "git+https://github.com/Ptyktos/transport?rev=c8a6e7822ded9a24e30ffc9deac2427eac084076"; flake = false; };
    ptyktos-verdict = { url = "git+https://github.com/Ptyktos/verdict?rev=6ea80e44c753e697dfc124bc1eb9c59f37305866"; flake = false; };
    aim = { url = "git+https://github.com/webfold-ai/aim?rev=db1826fc0986f0f6f7dac582674ce631dcc3934b"; flake = false; };
    apeiron-1c = { url = "git+https://github.com/webfold-ai/apeiron?rev=1c3d4a1da565cde409f6f3cb343086aa6853eb9c"; flake = false; };
    apeiron-85 = { url = "git+https://github.com/webfold-ai/apeiron?rev=85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc"; flake = false; };
    apeiron-b1 = { url = "git+https://github.com/webfold-ai/apeiron?rev=b101b156b0924af19a8fd40dfcd5ab1ab7343ca6"; flake = false; };
    apeiron-d0 = { url = "git+https://github.com/webfold-ai/apeiron?rev=d0eda3226193542949306f767d7280404921546f"; flake = false; };
    apeiron-e8 = { url = "git+https://github.com/webfold-ai/apeiron?rev=e8dab3e1db6aa171c1981f75c59e46cfbc0e513a"; flake = false; };
    autofold = { url = "git+https://github.com/webfold-ai/autofold?rev=9fe9e7e9b88f9eb2bc5de08a7aa4b50fd2eb5bd2"; flake = false; };
    conduit-86 = { url = "git+https://github.com/webfold-ai/conduit?rev=8637b755f0a12ecfbee2b5d6f2de1d271bf8f6db"; flake = false; };
    conduit-8b = { url = "git+https://github.com/webfold-ai/conduit?rev=8b1381d2e926f81bd20a8d97b6d30902a966a298"; flake = false; };
    guardfold-1c = { url = "git+https://github.com/webfold-ai/guardfold?rev=1c40b98fd1cceae7b94696feb56eda70c29ee365"; flake = false; };
    guardfold-22 = { url = "git+https://github.com/webfold-ai/guardfold?rev=22a206048dc7b76c0bec5b3bce9ebb343a61d624"; flake = false; };
    iotadb-03 = { url = "git+https://github.com/webfold-ai/iotadb?rev=036fc9b2a6adb6eb9eb4adc042e2fa0e9bcfc888"; flake = false; };
    iotadb-d3 = { url = "git+https://github.com/webfold-ai/iotadb?rev=d3b8214895e55d2e802be27a9a1aabf293271fb7"; flake = false; };
    iotadb-d9 = { url = "git+https://github.com/webfold-ai/iotadb?rev=d91097192c2f07a8a90bdfd3c9e0faf85fcb0f07"; flake = false; };
    modelfold = { url = "git+https://github.com/webfold-ai/modelfold?rev=1c19cc8c98b48834e72b325c8a172543190d6ad6"; flake = false; };
    sangsec = { url = "git+https://github.com/webfold-ai/sangsec?rev=05fec3b239f228ff450f2a6ab43afd66511dbe5c"; flake = false; };
    servelet-09 = { url = "git+https://github.com/webfold-ai/servelet?rev=098a59421f3351866c1057a7e469cdd36076be8c"; flake = false; };
    servelet-88 = { url = "git+https://github.com/webfold-ai/servelet?rev=88747089a97960e953e4135eec1518843c83b997"; flake = false; };
    talon = { url = "git+https://github.com/webfold-ai/talon?rev=fad2caebd1d0babc93ed4e301f82a58ac81a06aa"; flake = false; };
    terredactal = { url = "git+https://github.com/webfold-ai/terredactal?rev=b9ec6403f0b2a8a18a170f82af8bee12bfb35b55"; flake = false; };
    tokenizer = { url = "git+https://github.com/webfold-ai/tokenizer?rev=e54d20eb33c23655da166ff2cc28331ed60ba43b"; flake = false; };
    transcode-86 = { url = "git+https://github.com/webfold-ai/transcode?rev=86f18808c43789c8c43f87f7f01f040318146e06"; flake = false; };
    transcode-f8 = { url = "git+https://github.com/webfold-ai/transcode?rev=f855e4217105863354f58c1d1c840685fff6e44b"; flake = false; };
    transport-52 = { url = "git+https://github.com/webfold-ai/transport?rev=52d413a66305ca17d81061c67e8acb85e87df059"; flake = false; };
    transport-74 = { url = "git+https://github.com/webfold-ai/transport?rev=74e3ce1beb2988cb4ddf20c20a501e73e83bd9e4"; flake = false; };
    wirefold-19 = { url = "git+https://github.com/webfold-ai/wirefold?rev=19f59c44bfe81fa80b6a976813dd0bf54c280bbb"; flake = false; };
    wirefold-28 = { url = "git+https://github.com/webfold-ai/wirefold?rev=28d875794d4541eb952d23984be411348dc3f1c0"; flake = false; };
    wirefold-98 = { url = "git+https://github.com/webfold-ai/wirefold?rev=98df8bfb8051fb24ca43ce3ddc446641684ef8f9"; flake = false; };
    wirefold-ba = { url = "git+https://github.com/webfold-ai/wirefold?rev=ba9a71284844cd1a7f14ae3b7105ad972aaa9e07"; flake = false; };
    wirefold-fd = { url = "git+https://github.com/webfold-ai/wirefold?rev=fdbad94b2ae9fbd9a03e5ade29fbc83529f7609f"; flake = false; };
  };

  outputs = inputs@{ self, caretaker, telos-source, wizard-source, ... }:
    let
      system = "x86_64-linux";
      pkgs = caretaker.inputs.nixpkgs.legacyPackages.${system};
      # Same URL/revision keys as the actual locks, including multiple revisions.
      # No Cargo membership/manifest/lock rewriting occurs.
      gitInputs = builtins.listToAttrs (map (pair: {
        name = "https://github.com/${builtins.elemAt pair 0}#${(builtins.elemAt pair 1).rev}";
        value = builtins.elemAt pair 1;
      }) [
        [ "Ptyktos/aim" inputs.ptyktos-aim ]
        [ "Ptyktos/guardfold" inputs.ptyktos-guardfold ]
        [ "Ptyktos/modelfold" inputs.ptyktos-modelfold ]
        [ "Ptyktos/pii-svc" inputs.ptyktos-pii ]
        [ "Ptyktos/relayfold" inputs.ptyktos-relayfold ]
        [ "Ptyktos/sangsec" inputs.ptyktos-sangsec ]
        [ "Ptyktos/servelet" inputs.ptyktos-servelet ]
        [ "Ptyktos/transport" inputs.ptyktos-transport ]
        [ "Ptyktos/verdict" inputs.ptyktos-verdict ]
        [ "webfold-ai/aim" inputs.aim ]
        [ "webfold-ai/apeiron" inputs.apeiron-1c ]
        [ "webfold-ai/apeiron" inputs.apeiron-85 ]
        [ "webfold-ai/apeiron" inputs.apeiron-b1 ]
        [ "webfold-ai/apeiron" inputs.apeiron-d0 ]
        [ "webfold-ai/apeiron" inputs.apeiron-e8 ]
        [ "webfold-ai/autofold" inputs.autofold ]
        [ "webfold-ai/conduit" inputs.conduit-86 ]
        [ "webfold-ai/conduit" inputs.conduit-8b ]
        [ "webfold-ai/guardfold" inputs.guardfold-1c ]
        [ "webfold-ai/guardfold" inputs.guardfold-22 ]
        [ "webfold-ai/iotadb" inputs.iotadb-03 ]
        [ "webfold-ai/iotadb" inputs.iotadb-d3 ]
        [ "webfold-ai/iotadb" inputs.iotadb-d9 ]
        [ "webfold-ai/modelfold" inputs.modelfold ]
        [ "webfold-ai/sangsec" inputs.sangsec ]
        [ "webfold-ai/servelet" inputs.servelet-09 ]
        [ "webfold-ai/servelet" inputs.servelet-88 ]
        [ "webfold-ai/talon" inputs.talon ]
        [ "webfold-ai/terredactal" inputs.terredactal ]
        [ "webfold-ai/tokenizer" inputs.tokenizer ]
        [ "webfold-ai/transcode" inputs.transcode-86 ]
        [ "webfold-ai/transcode" inputs.transcode-f8 ]
        [ "webfold-ai/transport" inputs.transport-52 ]
        [ "webfold-ai/transport" inputs.transport-74 ]
        [ "webfold-ai/wirefold" inputs.wirefold-19 ]
        [ "webfold-ai/wirefold" inputs.wirefold-28 ]
        [ "webfold-ai/wirefold" inputs.wirefold-98 ]
        [ "webfold-ai/wirefold" inputs.wirefold-ba ]
        [ "webfold-ai/wirefold" inputs.wirefold-fd ]
      ]);
      common = {
        inherit system gitInputs;
        rustChannel = "1.99.0";
        bins = [ "telos-hook" ];
        extraNativeBuildInputs = p: [ p.git p.python3 ];
        env = {
          CARGO_BUILD_JOBS = "1";
          CARGO_BUILD_TARGET = "x86_64-unknown-linux-gnu";
          CARGO_INCREMENTAL = "0";
          CARGO_NET_OFFLINE = "true";
          RUST_TEST_THREADS = "1";
        };
      };
      telos = caretaker.lib.mkRustPipeline (common // {
        name = "telos-harness-floor";
        src = telos-source;
        cargoExtraArgs = "--locked -p telos-harness -p telos-hook";
      });
      wizard = caretaker.lib.mkRustPipeline (common // {
        name = "wizard-harness-update";
        src = wizard-source;
        bins = [ "webfold-wizard" ];
        cargoExtraArgs = "--locked";
      });
      # Explicit target builds only, not automatic recursive realization of deps.
      # Exact source/vendor/toolchain/BUILD closure must be materialized and
      # admitted separately before running either target in its bounded unit.
      qualify = pipeline: command: install: pipeline.checks.test.overrideAttrs (_: {
        cargoArtifacts = null;
        buildPhaseCargoCommand = command;
        installPhaseCommand = install;
        doInstallCargoArtifacts = false;
      });
    in {
      packages.${system} = {
        telos-qualification = qualify telos ''
          export CARGO_TARGET_DIR="$PWD/target"
          mkdir -p receipts
          sha256sum Cargo.lock > receipts/lock-before.sha256
          cargo test --locked --offline -p telos-harness --lib --tests -- --test-threads=1
          cargo test --locked --offline -p telos-hook --bin telos-hook --tests -- --test-threads=1
          cargo build --locked --offline --release -p telos-hook --bin telos-hook
          python3 ${./fixture.py} --binary "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/telos-hook" \
            --root "$TMPDIR/floor111-fixture" --output receipts/production-cli.json
          sha256sum -c receipts/lock-before.sha256
          sha256sum "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/telos-hook" > receipts/binary.sha256
        '' ''
          mkdir -p "$out/bin" "$out/receipts"
          cp "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/telos-hook" "$out/bin/telos-hook"
          cp receipts/* "$out/receipts/"
        '';
        wizard-qualification = qualify wizard ''
          export CARGO_TARGET_DIR="$PWD/target"
          mkdir -p receipts
          sha256sum Cargo.lock > receipts/lock-before.sha256
          cargo test --locked --offline --lib --tests -- --test-threads=1
          cargo build --locked --offline --release --bin webfold-wizard
          python3 ${./wizard_fixture.py} --binary "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/webfold-wizard" \
            --root "$TMPDIR/wizard111-fixture" --output receipts/production-cli.json
          sha256sum -c receipts/lock-before.sha256
          sha256sum "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/webfold-wizard" > receipts/binary.sha256
        '' ''
          mkdir -p "$out/bin" "$out/receipts"
          cp "$CARGO_TARGET_DIR/x86_64-unknown-linux-gnu/release/webfold-wizard" "$out/bin/webfold-wizard"
          cp receipts/* "$out/receipts/"
        '';
        telos-vendor = telos.checks.test.cargoVendorDir;
        wizard-vendor = wizard.checks.test.cargoVendorDir;
        compiler = telos.toolchain.build;
      };
      # Expose the separate house test gates, without claiming that unrelated
      # fmt/audit/etc checks ran in the named qualification packets.
      checks.${system} = { telos = telos.checks.test; wizard = wizard.checks.test; };
    };
}
