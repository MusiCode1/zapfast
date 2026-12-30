# Builds the checkout with the pinned egui and the patches beside this file.
set -euo pipefail
here=$(dirname "$0")
rev=$(sed -nE 's/^eframe = .*crmne\/egui", rev = "([0-9a-f]+)".*/\1/p' Cargo.toml)
git init -q egui
git -C egui fetch -q --depth 1 https://github.com/crmne/egui "$rev"
git -C egui checkout -q FETCH_HEAD
git -C egui apply < "$here/eframe.patch"
git -C egui apply < "$here/eframe.windows.patch"
sed -E -i 's#^([a-z_-]+) = \{ git = "https://github.com/crmne/egui", rev = "[0-9a-f]+"#\1 = { path = "egui/crates/\1"#' Cargo.toml
grep -n 'egui/crates' Cargo.toml
