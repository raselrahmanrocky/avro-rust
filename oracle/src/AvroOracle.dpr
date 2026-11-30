{ Delphi oracle harness for the Avro engine rewrite.          -*- Delphi -*- }

{ Captures the edit stream the Delphi engine emits for a key sequence, so the
  Rust engine can be compared against what Avro actually did instead of against
  what the plan says it should do (R-D5).

  Both layout classes already have the sink for exactly this: `OnRawEmit` is
  called instead of SendInput, so nothing is typed into the foreground window
  and no message pump, hook or form is involved.

  Usage:
      AvroOracle.exe <layout.avrolayout> <modern|old> <keys.tsv> <edits.tsv>

  keys.tsv:   id<TAB>vk,vk,vk              (decimal virtual keys, no modifiers)
  edits.tsv:  id<TAB>field<TAB>field...    (one field per key press)

  A field is `erase|text` for the edit that press produced, or empty when the
  press produced none (a consumed key: a buffered kar, a swallowed backspace).
  Text is written as UTF-8. Only unshifted keys can be driven: the modifier
  state comes from GetKeyState inside KeyboardFunctions, so a head-less run
  cannot fake Shift, and pretending otherwise would capture a different
  engine's output. }

program AvroOracle;

{$APPTYPE CONSOLE}

uses
  System.SysUtils,
  System.Classes,
  System.Generics.Collections,
  Winapi.Windows,
  Vcl.Forms,
  uRegistrySettings,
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

function SplitKeys(const Keys: string): TArray<Integer>;
var
  Parts: TArray<string>;
  I: Integer;
begin
  Parts := Keys.Split([',']);
  SetLength(Result, Length(Parts));
  for I := 0 to High(Parts) do
    Result[I] := StrToInt(Parts[I]);
end;

var
  LayoutPath, Style, KeysFile, OutFile: string;
  Input, Output: TStringList;
  Collector: TCollector;
  Modern: TGenericLayoutModern;
  Old: TGenericLayoutOld;
  Line, CaseId, KeyList: string;
  Tab: Integer;
  Keys: TArray<Integer>;
  Vk: Integer;
  Block: Boolean;

begin
  if ParamCount < 4 then
  begin
    Writeln('usage: AvroOracle <layout.avrolayout> <modern|old> <keys.tsv> <edits.tsv>');
    Halt(2);
  end;

  LayoutPath := ParamStr(1);
  Style := ParamStr(2);
  KeysFile := ParamStr(3);
  OutFile := ParamStr(4);

  ApplyDefaultSettings;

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
      if SameText(Style, 'modern') then
      begin
        Modern := TGenericLayoutModern.Create;
        try
          Modern.OnRawEmit := Collector.Emit;
          Modern.SetKeyboardModeOverride(True, Ord(Bangla));
          for Vk in Keys do
          begin
            Block := False;
            Modern.ProcessVKeyDown(Vk, Block);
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
          for Vk in Keys do
          begin
            Block := False;
            Old.ProcessVKeyDown(Vk, Block);
            Collector.KeyDone;
          end;
        finally
          Old.Free;
        end;
      end;

      Output.Add(CaseId + #9 + Collector.Line);
    end;

    Output.SaveToFile(OutFile, TEncoding.UTF8);
  finally
    Collector.Free;
    Output.Free;
    Input.Free;
  end;
end.
