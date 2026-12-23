{ pkgs, ... }:

{
  packages = [ pkgs.just ];

  # This includes cargo, clippy, rustfmt, and rust-analyzer.
  languages.rust.enable = true;

  # See full reference at https://devenv.sh/reference/options/
}
