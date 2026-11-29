{
  description = "Development environment for secondbrain";
  inputs.naw.url = "github:SpreadZhao/NAW";
  outputs = { naw, ... }: naw.lib.mkWorkspace {
    packages = pkgs: with pkgs; [ cargo rustc rustfmt git git-annex nodejs ];
  };
}
