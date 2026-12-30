#!/usr/bin/env bash
set -euo pipefail

zip=${1:?Windows の zip を渡してください}
version=${2:?バージョンを渡してください}
out=${3:-${zip%.zip}.msi}
root=$(cd "$(dirname "$0")/.." && pwd)
product=$(sh "$root/scripts/version.sh" msi "$version")
work=$(mktemp -d)
trap 'rm -rf "${work}"' EXIT

7z x "$zip" "-o$(cygpath -w "$work/zip")" >/dev/null
components=
number=0
for file in "$work"/zip/*/*; do
  [ -f "$file" ] || { echo "zip の中にファイルでないものがあります: ${file}" >&2; exit 1; }
  number=$((number + 1))
  components+="<Component Id=\"c${number}\" Guid=\"*\"><File Id=\"f${number}\" KeyPath=\"yes\" Name=\"$(basename "$file")\" Source=\"$(cygpath -w "$file")\" /></Component>"
done

cat > "$work/app.wxs" <<WXS
<?xml version="1.0" encoding="utf-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Product Id="*" Name="Malakt Mahoz" Language="1033" Version="${product}" Manufacturer="ema0315" UpgradeCode="8F0C6B52-3D1E-4C8B-9E57-2A4D7B1C90E3">
    <Package InstallerVersion="500" Compressed="yes" InstallScope="perUser" InstallPrivileges="limited" />
    <MediaTemplate EmbedCab="yes" CompressionLevel="high" />
    <MajorUpgrade AllowSameVersionUpgrades="yes" DowngradeErrorMessage="A newer version of Malakt Mahoz is already installed." />
    <Condition Message="Malakt Mahoz is already installed. You can remove it from Installed apps in Settings.">NOT Installed OR REMOVE="ALL"</Condition>
    <Property Id="REINSTALLMODE" Value="amus" />
    <Property Id="ARPNOMODIFY" Value="1" />
    <Property Id="ARPNOREPAIR" Value="1" />
    <Icon Id="icon.ico" SourceFile="$(cygpath -w "$root/crates/app/assets/icon/icon.ico")" />
    <Property Id="ARPPRODUCTICON" Value="icon.ico" />
    <Directory Id="TARGETDIR" Name="SourceDir">
      <Directory Id="LocalAppDataFolder">
        <Directory Id="ProgramsDir" Name="Programs">
          <Directory Id="INSTALLFOLDER" Name="Malakt Mahoz" />
        </Directory>
      </Directory>
      <Directory Id="ProgramMenuFolder" />
    </Directory>
    <Feature Id="App">
      <ComponentGroupRef Id="Files" />
      <ComponentRef Id="Around" />
      <ComponentRef Id="Shortcut" />
    </Feature>
    <DirectoryRef Id="INSTALLFOLDER">
      <Component Id="Around" Guid="*">
        <RegistryValue Root="HKCU" Key="Software\Malakt Mahoz\msi" Name="path" Type="integer" Value="1" KeyPath="yes" />
        <Environment Id="Path" Name="PATH" Value="[LocalAppDataFolder]Programs\Malakt Mahoz" Part="last" Action="set" System="no" Permanent="no" />
        <RemoveFile Id="Old" Name="*.old" On="uninstall" />
        <RemoveFile Id="Old2" Name="*.old2" On="uninstall" />
        <RemoveFile Id="Old3" Name="*.old3" On="uninstall" />
        <RemoveFile Id="New" Name="*.new" On="uninstall" />
        <RemoveFolder Id="Folder" On="uninstall" />
      </Component>
    </DirectoryRef>
    <DirectoryRef Id="ProgramMenuFolder">
      <Component Id="Shortcut" Guid="*">
        <RegistryValue Root="HKCU" Key="Software\Malakt Mahoz\msi" Name="shortcut" Type="integer" Value="1" KeyPath="yes" />
        <Shortcut Id="Start" Name="Malakt Mahoz" Target="[INSTALLFOLDER]malakt-mahoz.exe" WorkingDirectory="INSTALLFOLDER" />
      </Component>
    </DirectoryRef>
    <ComponentGroup Id="Files" Directory="INSTALLFOLDER">${components}</ComponentGroup>
  </Product>
</Wix>
WXS

"${WIX}bin/candle.exe" -nologo -arch x64 -out "$(cygpath -w "$work/app.wixobj")" "$(cygpath -w "$work/app.wxs")"
"${WIX}bin/light.exe" -nologo -sval -out "$(cygpath -w "$work/app.msi")" "$(cygpath -w "$work/app.wixobj")"
mv "$work/app.msi" "$out"
ls -l "$out"
