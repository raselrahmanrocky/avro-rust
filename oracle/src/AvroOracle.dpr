{ Delphi oracle harness for the Avro engine rewrite.          -*- Delphi -*- }

{ Captures the edit stream the Delphi engine emits for a key sequence, so the
  Rust engine can be compared against what Avro actually did instead of against
  what the plan says it should do (R-D5).

  Both layout classes already have the sink for exactly this: `OnRawEmit` is
  called instead of SendInput, so nothing is typed into the foreground window
  and no message pump, hook or form is involved.

  Usage:
      AvroOracle.exe <layout.avrolayout> <modern|old> <keys.tsv> <edits.tsv> [unicode|ansi]
      AvroOracle.exe convert <unicode|ansi> <texts.tsv> <converted.tsv> [mapping.json]

  The second form runs `TUnicodeToBijoy2000` itself, with no layout and no
  engine: `texts.tsv` is `id<TAB>unicode text` and `converted.tsv` is
  `id<TAB>the bytes Convert returns`. It is how the ANSI converter is compared
  byte for byte, separately from the edit streams the layout engines emit.

  The fifth argument selects the output mode Avro's `OutputIsBijoy` setting
  chooses: `unicode` (the default) or `ansi`, where the engines convert through
  `clsUnicodeToBijoy2000` and emit Bijoy-ANSI bytes with their own, wider erase
  units instead of Unicode text.

  keys.tsv:   id<TAB>press,press,press       (see below)
  edits.tsv:  id<TAB>field<TAB>field...    (one field per key press)

  A press is a decimal virtual key with an optional modifier suffix: `s` for
  Shift held, `a` for AltGr held, in that order (`83s` = Shift+S, `69a` =
  AltGr+E). A press with no suffix is unshifted. Suffixes describe the state
  the engine should observe for that press only, exactly as holding the key
  down for it would.

  A field is `erase|text` for the edit that press produced, or empty when the
  press produced none (a consumed key: a buffered kar, a swallowed backspace).
  Text is written as UTF-8.

  How the modifier state is supplied: the layout classes read it through
  KeyboardFunctions (`IsLogicalShift`, `IsTrueShift`, `IsAltGr`, and Caps Lock
  through IsKeyToggledOn), which ask the OS via GetAsyncKeyState/GetKeyState.
  A head-less process cannot hold a key, so this harness rewrites its own
  import table entry for those two functions before the first case runs: the
  engine is the shipped one, and the OS answers "Shift is down" for the press
  that asked for it. Nothing outside this process is touched, and no unit in
  the checkout is edited. Keys the harness does not model (VK_LWIN and
  friends) still reach the real GetAsyncKeyState. }

program AvroOracle;

{$APPTYPE CONSOLE}

uses
  System.SysUtils,
  System.Classes,
  System.IOUtils,
  System.Generics.Collections,
  Winapi.Windows,
  Vcl.Forms,
  uRegistrySettings,
  clsUnicodeToBijoy2000,
  KeyboardLayoutLoader,
  clsLayout,
  clsGenericLayoutModern,
  clsGenericLayoutOld;

type
  { One object method per stream, because `OnRawEmit` is `of object`. }
  TCollector = class
  public
    Fields: TStringList;
    Current: string;
    constructor Create;
    destructor Destroy; override;
    procedure Emit(const EraseCount: Integer; const Text: string);
    procedure KeyDone;
    function Line: string;
  end;

  { One press of a capture: the virtual key and the modifiers held for it. }
  TKeyPress = record
    Vk: Integer;
    Shift: Boolean;
    AltGr: Boolean;
  end;

  TGetAsyncKeyState = function(vKey: Integer): SHORT; stdcall;
  TGetKeyState = function(vKey: Integer): SHORT; stdcall;

constructor TCollector.Create;
begin
  inherited;
  Fields := TStringList.Create;
  Current := '';
end;

destructor TCollector.Destroy;
begin
  Fields.Free;
  inherited;
end;

procedure TCollector.Emit(const EraseCount: Integer; const Text: string);
begin
  if Current <> '' then
    Current := Current + ';';
  Current := Current + IntToStr(EraseCount) + '|' + Text;
end;

procedure TCollector.KeyDone;
begin
  Fields.Add(Current);
  Current := '';
end;

function TCollector.Line: string;
var
  I: Integer;
begin
  Result := '';
  for I := 0 to Fields.Count - 1 do
  begin
    if I > 0 then
      Result := Result + #9;
    Result := Result + Fields[I];
  end;
end;

{ The modifier state the engine will observe, and the real OS answers for every
  key the harness does not model. }
var
  ShiftHeld: Boolean = False;
  AltGrHeld: Boolean = False;
  RealGetAsyncKeyState: TGetAsyncKeyState = nil;
  RealGetKeyState: TGetKeyState = nil;

function FakeGetAsyncKeyState(vKey: Integer): SHORT; stdcall;
begin
  case vKey of
    VK_SHIFT, VK_LSHIFT, VK_RSHIFT:
      begin
        if ShiftHeld then
          Exit(SHORT($8000));
        Exit(0);
      end;
    VK_CONTROL, VK_LCONTROL, VK_MENU, VK_LMENU:
      begin
        if AltGrHeld then
          Exit(SHORT($8000));
        Exit(0);
      end;
  end;
  Result := RealGetAsyncKeyState(vKey);
end;

{ Caps Lock is forced off: `IsLogicalShift` XORs it into the letter keys, and a
  head-less run must not depend on how the machine was left. }
function FakeGetKeyState(vKey: Integer): SHORT; stdcall;
begin
  if vKey = VK_CAPITAL then
    Exit(0);
  Result := RealGetKeyState(vKey);
end;

{ Points the import table entry `ProcName` of `DllName` at `Replacement`. }
procedure PatchImport(const DllName, ProcName: string; Replacement: Pointer);
var
  Base: NativeUInt;
  Dos: PImageDosHeader;
  Nt: PImageNtHeaders;
  Desc: PImageImportDescriptor;
  Lookup, Address, Index, Ordinal: NativeUInt;
  FuncName: PAnsiChar;
begin
  Base := NativeUInt(HInstance);
  Dos := PImageDosHeader(Base);
  if Dos^.e_magic <> IMAGE_DOS_SIGNATURE then
    Exit;
  Nt := PImageNtHeaders(Base + NativeUInt(Dos^._lfanew));
  if Nt^.Signature <> IMAGE_NT_SIGNATURE then
    Exit;

  Desc := PImageImportDescriptor(
    Base + NativeUInt(Nt^.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress));
  while Desc^.Name <> 0 do
  begin
    if SameText(string(AnsiString(PAnsiChar(Base + NativeUInt(Desc^.Name)))), DllName) then
    begin
      Lookup := NativeUInt(Desc^.OriginalFirstThunk);
      if Lookup = 0 then
        Lookup := NativeUInt(Desc^.FirstThunk);
      Address := NativeUInt(Desc^.FirstThunk);
      Index := 0;
      while PPointer(Base + Lookup + Index * SizeOf(Pointer))^ <> nil do
      begin
        Ordinal := NativeUInt(PPointer(Base + Lookup + Index * SizeOf(Pointer))^);
        if (Ordinal and $80000000) = 0 then
        begin
          FuncName := PAnsiChar(Base + Ordinal + 2);
          if SameText(string(AnsiString(FuncName)), ProcName) then
          begin
            PPointer(Base + Address + Index * SizeOf(Pointer))^ := Replacement;
            Exit;
          end;
        end;
        Inc(Index);
      end;
    end;
    Inc(Desc);
  end;
end;

{ Installs the two shims, or stops: a capture taken with the real answers would
  silently differ from the script. }
procedure InstallModifierShims;
var
  User32: HMODULE;
begin
  User32 := GetModuleHandle('user32.dll');
  if User32 = 0 then
  begin
    Writeln('oracle: user32.dll is not loaded');
    Halt(5);
  end;

  RealGetAsyncKeyState := TGetAsyncKeyState(GetProcAddress(User32, 'GetAsyncKeyState'));
  RealGetKeyState := TGetKeyState(GetProcAddress(User32, 'GetKeyState'));
  if not Assigned(RealGetAsyncKeyState) or not Assigned(RealGetKeyState) then
  begin
    Writeln('oracle: user32 has no GetAsyncKeyState/GetKeyState');
    Halt(5);
  end;

  PatchImport('user32.dll', 'GetAsyncKeyState', @FakeGetAsyncKeyState);
  PatchImport('user32.dll', 'GetKeyState', @FakeGetKeyState);
end;

{ The settings a first-run install writes (uRegistrySettings.pas:289-305), set
  explicitly: a head-less process has no registry values loaded, and an empty
  string is not the same as 'NO'. }
procedure ApplyDefaultSettings;
begin
  OldStyleReph := 'YES';
  VowelFormating := 'YES';
  NumPadBangla := 'YES';
  AutomaticallyFixChandra := 'YES';
  OutputIsBijoy := 'NO';
  IgnoreCapsLock := 'NO';
end;

function SplitKeys(const Keys: string): TArray<TKeyPress>;
var
  Parts: TArray<string>;
  I: Integer;
  Token: string;
begin
  Parts := Keys.Split([',']);
  SetLength(Result, Length(Parts));
  for I := 0 to High(Parts) do
  begin
    Token := Trim(Parts[I]);
    Result[I].Shift := False;
    Result[I].AltGr := False;
    if Token.EndsWith('a') then
    begin
      Result[I].AltGr := True;
      Delete(Token, Length(Token), 1);
    end;
    if Token.EndsWith('s') then
    begin
      Result[I].Shift := True;
      Delete(Token, Length(Token), 1);
    end;
    Result[I].Vk := StrToInt(Token);
  end;
end;

var
  LayoutPath, Style, KeysFile, OutFile, Mode, MappingFile: string;
  Converter: TUnicodeToBijoy2000;
  TextFile, ConvertedFile, TextId, Source: string;
  TextInput, TextOutput: TStringList;
  TabAt: Integer;
  Input, Output: TStringList;
  Collector: TCollector;
  Modern: TGenericLayoutModern;
  Old: TGenericLayoutOld;
  Line, CaseId, KeyList: string;
  Tab, I: Integer;
  Keys: TArray<TKeyPress>;
  Block: Boolean;

begin
  if (ParamCount >= 3) and SameText(ParamStr(1), 'convert') then
  begin
    { Converter-only mode: load the converter's default tables and translate
      each line, so a dump from `Convert` can be compared byte for byte with
      the Rust port and with `poriborton`. }
    TextFile := ParamStr(3);
    ConvertedFile := ParamStr(4);
    ApplyDefaultSettings;
    ResetAnsiToDefaults;
    { An ANSI mapping file (`Ansi V1` … `Ansi V7` in the shipped assets) is
      the whole engine for the converter: loading one replaces the compiled-in
      default table, exactly as the version picker does. }
    if ParamCount >= 5 then
      LoadAnsiMappingFromJSON(TFile.ReadAllText(ParamStr(5), TEncoding.UTF8));
    TextInput := TStringList.Create;
    TextOutput := TStringList.Create;
    Converter := TUnicodeToBijoy2000.Create;
    try
      TextInput.LoadFromFile(TextFile, TEncoding.UTF8);
      for Line in TextInput do
      begin
        if Trim(Line) = '' then
          Continue;
        TabAt := Line.IndexOf(#9);
        if TabAt < 0 then
        begin
          Writeln('oracle: line without a tab: ', Line);
          Halt(4);
        end;
        TextId := Line.Substring(0, TabAt);
        Source := Line.Substring(TabAt + 1);
        TextOutput.Add(TextId + #9 + Converter.Convert(Source));
      end;
      TextOutput.SaveToFile(ConvertedFile, TEncoding.UTF8);
    finally
      Converter.Free;
      TextOutput.Free;
      TextInput.Free;
    end;
    Halt(0);
  end;

  if ParamCount < 4 then
  begin
    Writeln('usage: AvroOracle <layout.avrolayout> <modern|old> <keys.tsv> <edits.tsv>');
    Writeln('       AvroOracle convert <unicode|ansi> <texts.tsv> <converted.tsv>');
    Halt(2);
  end;

  LayoutPath := ParamStr(1);
  Style := ParamStr(2);
  KeysFile := ParamStr(3);
  OutFile := ParamStr(4);
  Mode := 'unicode';
  if ParamCount >= 5 then
    Mode := ParamStr(5);
  MappingFile := '';
  if ParamCount >= 6 then
    MappingFile := ParamStr(6);
  if (not SameText(Mode, 'unicode')) and (not SameText(Mode, 'ansi')) then
  begin
    Writeln('oracle: unknown output mode ', Mode, ' (expected unicode or ansi)');
    Halt(2);
  end;

  ApplyDefaultSettings;
  { The one setting the capture is about: every other default stays as a
    first-run install writes it. }
  if SameText(Mode, 'ansi') then
    OutputIsBijoy := 'YES';
  if MappingFile <> '' then
    LoadAnsiMappingFromJSON(TFile.ReadAllText(MappingFile, TEncoding.UTF8));
  InstallModifierShims;

  { LoadLayout uses the VCL XML document, whose MSXML backend needs COM and a
    TApplication; a console process has neither otherwise. It also assumes
    Init_KeyboardLayout has already created the KeyData dictionary. }
  Application.Initialize;
  Init_KeyboardLayoutData;

  if not LoadLayout(LayoutPath) then
  begin
    Writeln('oracle: cannot load layout ', LayoutPath);
    Halt(3);
  end;

  Input := TStringList.Create;
  Output := TStringList.Create;
  Collector := TCollector.Create;
  try
    Input.LoadFromFile(KeysFile, TEncoding.UTF8);

    for Line in Input do
    begin
      if Trim(Line) = '' then
        Continue;
      Tab := Line.IndexOf(#9);
      if Tab < 0 then
      begin
        Writeln('oracle: line without a tab: ', Line);
        Halt(4);
      end;

      CaseId := Line.Substring(0, Tab);
      KeyList := Line.Substring(Tab + 1);
      Keys := SplitKeys(KeyList);

      Collector.Fields.Clear;
      Collector.Current := '';
      ShiftHeld := False;
      AltGrHeld := False;
      if SameText(Style, 'modern') then
      begin
        Modern := TGenericLayoutModern.Create;
        try
          Modern.OnRawEmit := Collector.Emit;
          Modern.SetKeyboardModeOverride(True, Ord(Bangla));
          for I := 0 to High(Keys) do
          begin
            ShiftHeld := Keys[I].Shift;
            AltGrHeld := Keys[I].AltGr;
            Block := False;
            Modern.ProcessVKeyDown(Keys[I].Vk, Block);
            Collector.KeyDone;
          end;
        finally
          Modern.Free;
        end;
      end
      else
      begin
        Old := TGenericLayoutOld.Create;
        try
          Old.OnRawEmit := Collector.Emit;
          Old.SetKeyboardModeOverride(True, Ord(Bangla));
          for I := 0 to High(Keys) do
          begin
            ShiftHeld := Keys[I].Shift;
            AltGrHeld := Keys[I].AltGr;
            Block := False;
            Old.ProcessVKeyDown(Keys[I].Vk, Block);
            Collector.KeyDone;
          end;
        finally
          Old.Free;
        end;
      end;
      ShiftHeld := False;
      AltGrHeld := False;

      Output.Add(CaseId + #9 + Collector.Line);
    end;

    Output.SaveToFile(OutFile, TEncoding.UTF8);
  finally
    Collector.Free;
    Output.Free;
    Input.Free;
  end;
end.
