#!/usr/bin/env bash
# Builds the Delphi oracle harness against a local Avro checkout.
#
#   oracle/build.sh [path-to-Avro-Dev]
#
# The checkout is read-only here: dcc32 writes .dcu/.exe into oracle/dcu and
# oracle/bin, and nothing is written under the checkout itself.

set -euo pipefail

AVRO_DEV="${1:-/c/Users/rasel/Desktop/Avro-Dev}"
PROJECT="$AVRO_DEV/Keyboard and Spell checker"
DCC="${DCC32:-/c/Program Files (x86)/Embarcadero/Studio/23.0/bin/dcc32}"
LIB_DIR="${BDS_LIB:-/c/Program Files (x86)/Embarcadero/Studio/23.0/lib/Win32/release}"

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ ! -x "$DCC" ]; then
    echo "build.sh: dcc32 not found at $DCC (set DCC32=...)" >&2
    exit 2
fi
if [ ! -d "$PROJECT" ]; then
    echo "build.sh: no Avro checkout at $PROJECT" >&2
    exit 2
fi

mkdir -p "$here/bin" "$here/dcu"

# Every directory holding a .pas in the checkout, because the layout classes
# reach across Units/, Classes/ and Forms/.
units="$(
    cd "$PROJECT"
    find . -name '*.pas' -printf '%h\n' | sort -u |
        while IFS= read -r dir; do cygpath -w "$PWD/$dir"; done |
        awk 'BEGIN { ORS = ";" } { print }'
)"
lib="$(cygpath -w "$LIB_DIR")"
namespaces='System;System.Win;System.Classes;System.SysUtils;System.Variants;System.NetEncoding;System.Generics.Collections;Winapi;Winapi.Windows;Winapi.Messages;Vcl;Vcl.Imaging;Vcl.Imaging.jpeg;Vcl.Imaging.pngimage;Vcl.Graphics;Vcl.Controls;Vcl.Forms;Vcl.Dialogs;Vcl.StdCtrls;Vcl.ExtCtrls;Vcl.ImgList;Vcl.ComCtrls;Vcl.Menus;Vcl.Themes;Data;Data.DB;Xml;Soap;Soap.EncdDecd'

# cwd matters: the units include '../ProjectDefines.inc', which dcc32 resolves
# against the project directory, not against the unit's own directory.
cd "$PROJECT"
echo "oracle: compiling $here/src/AvroOracle.dpr"
"$DCC" -B -Q \
    -U"${units}${lib}" \
    -NS"$namespaces" \
    -E"$(cygpath -w "$here/bin")" \
    -NU"$(cygpath -w "$here/dcu")" \
    "$(cygpath -w "$here/src/AvroOracle.dpr")"
echo "oracle: built $here/bin/AvroOracle.exe"
