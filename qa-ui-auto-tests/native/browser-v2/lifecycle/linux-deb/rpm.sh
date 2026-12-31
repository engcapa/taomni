# Debian RPM interoperability only. Source inside the disposable test image.
# Like installed_linux_formats.py, rely on Debian for the runtime packages.
# Enforce the declared requirements explicitly before every transaction.
function isolated_rpm() {
  test "$(stat -f -c %T /var/lib/dpkg)" = tmpfs
  test "$(id -u)" -ne 0
  bwrap --unshare-all --new-session --die-with-parent --uid 0 --gid 0 --cap-drop ALL \
    --bind / / --proc /proc --dev /dev --ro-bind /source /source --ro-bind /deps /deps \
    --chdir /tmp rpm --dbpath /var/lib/bv2-rpm "$@"
}

function check_rpm_dependencies() {
  local requirements scripts library package
  test -f /etc/debian_version
  requirements=$(isolated_rpm -qp --requires "$1" | grep -v '^rpmlib(' | LC_ALL=C sort)
  test "$requirements" = $'libgtk-3.so.0()(64bit)\nlibwebkit2gtk-4.1.so.0()(64bit)\nnftables'
  scripts=$(isolated_rpm -qp --scripts --triggers "$1")
  test -z "$scripts"
  for package in nftables libgtk-3-0t64 libwebkit2gtk-4.1-0; do
    test "$(dpkg-query -W -f='${Status} ${Architecture}' "$package")" = "install ok installed amd64"
  done
  nft --version
  for library in libgtk-3.so.0 libwebkit2gtk-4.1.so.0; do
    test -s "/usr/lib/x86_64-linux-gnu/$library"
    dpkg-query -S "/usr/lib/x86_64-linux-gnu/$library"
  done
}

function install_rpm() {
  local version=$1 exe=$2 path="/source/$1.rpm" operation result
  local fields='%{NAME} %{VERSION} %{ARCH}' expected="taomni $1 x86_64"
  if test "$version" = 0.6.13; then
    mkdir /var/lib/bv2-rpm
    isolated_rpm --initdb
    operation=--install
  else
    operation=--upgrade
  fi
  test "$(isolated_rpm -qp --qf "$fields" "$path")" = "$expected"
  isolated_rpm -K "$path"
  check_rpm_dependencies "$path"
  # The isolated RPM database cannot represent the Debian packages above.
  isolated_rpm "$operation" --nodeps "$path"
  test "$(isolated_rpm -q --qf "$fields" taomni)" = "$expected"
  test "$(isolated_rpm -qf --qf "$fields" /usr/bin/taomni)" = "$expected"
  test "$(sha256sum /usr/bin/taomni | cut -d' ' -f1)" = "$exe"
  result=$(ldd /usr/bin/taomni)
  if grep -q 'not found' <<< "$result"; then exit 1; fi
  isolated_rpm -ql taomni | LC_ALL=C sort >"/output/list-$version"
  echo "Registered $expected, Debian runtime dependencies"
}

function remove_rpm() {
  isolated_rpm --erase taomni
  local result
  result=$(isolated_rpm -qa)
  test -z "$result"
  echo "Temporary RPM database empty after removal"
}
