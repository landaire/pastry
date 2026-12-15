"""Crate archives for the rules that reindeer generates."""

def http_archive(name, sha256, strip_prefix, urls, visibility = []):
    """Downloads a crate, or takes it from a local directory when offline.

    A Nix build has no network, so it unpacks every crate into the directory
    that `pastry.crate_sources` names, relative to this package.
    """
    sources = read_root_config("pastry", "crate_sources", "")
    if not sources:
        native.http_archive(
            name = name,
            sha256 = sha256,
            strip_prefix = strip_prefix,
            urls = urls,
            visibility = visibility,
        )
        return

    prefix = "{}/{}/".format(sources, strip_prefix)
    native.filegroup(
        name = name,
        srcs = {path[len(prefix):]: path for path in native.glob([prefix + "**"])},
        visibility = visibility,
    )
