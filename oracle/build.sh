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
#
# Duplicate unit names exist: SpellChecker/ carries its own
# uRegistrySettings.pas, clsRegistry_XMLSetting.pas, uDBase.pas and
# ufrmAbout.pas. dcc32 takes the first match on the search path, so the main
# project directories must come first and SpellChecker/ last; otherwise the
# layout classes compile against the spellchecker's smaller uRegistrySettings
# and EnableJoNukta is undeclared.
units="$(
    cd "$PROJECT"
    find . -name '*.pas' -printf '%h\n' | sort -u |
        awk '
            { dirs[NR] = $0 }
            END {
                for (i = 1; i <= NR; i++)
                    if (dirs[i] == "./Units" || dirs[i] == "./Classes" || dirs[i] == "./Forms")
                        print dirs[i]
                for (i = 1; i <= NR; i++)
                    if (dirs[i] != "./Units" && dirs[i] != "./Classes" && dirs[i] != "./Forms" && dirs[i] != "./SpellChecker")
                        print dirs[i]
                for (i = 1; i <= NR; i++)
                    if (dirs[i] == "./SpellChecker")
                        print dirs[i]
            }' |
        while IFS= read -r dir; do cygpath -w "$PWD/$dir"; done |
        awk 'BEGIN { ORS = ";" } { print }'
)"
# The main project includes the ANSI converter from its sibling directory
# (`Avro_Keyboard.dpr`: clsUnicodeToBijoy2000 in
# '..\legacy-delphi-converter\...'), so the harness needs it on the path too.
extra="$(cygpath -w "$AVRO_DEV/legacy-delphi-converter");"
lib="$(cygpath -w "$LIB_DIR")"
namespaces='System;System.Win;System.Classes;System.SysUtils;System.Variants;System.NetEncoding;System.Generics.Collections;Winapi;Winapi.Windows;Winapi.Messages;Vcl;Vcl.Imaging;Vcl.Imaging.jpeg;Vcl.Imaging.pngimage;Vcl.Graphics;Vcl.Controls;Vcl.Forms;Vcl.Dialogs;Vcl.StdCtrls;Vcl.ExtCtrls;Vcl.ImgList;Vcl.ComCtrls;Vcl.Menus;Vcl.Themes;Data;Data.DB;Xml;Soap;Soap.EncdDecd'

# cwd matters: the units include '../ProjectDefines.inc', which dcc32 resolves
# against the project directory, not against the unit's own directory.
cd "$PROJECT"
echo "oracle: compiling $here/src/AvroOracle.dpr"
"$DCC" -B -Q \
    -U"${units}${extra}${lib}" \
    -NS"$namespaces" \
    -E"$(cygpath -w "$here/bin")" \
    -NU"$(cygpath -w "$here/dcu")" \
    "$(cygpath -w "$here/src/AvroOracle.dpr")"
echo "oracle: built $here/bin/AvroOracle.exe"
