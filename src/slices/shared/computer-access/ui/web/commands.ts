import { PRINT, installerLine } from "#api";

/** Where a joined computer's launcher comes from, as the fleet tells it. */
export type Installation = { server?: string; installer?: string };

/**
 * What a person runs on a computer where no window came, whole: it renews the launcher and gives the yes. `machine` is
 * empty for the ship's own computer, which takes the installer of the release of the ship's `version`; a joined one is
 * told which installation by the id of the ship. Nothing while what would stand in the line is not as it must be.
 */
export function commands(machine: string, { server, installer }: Installation, version: string): { system: string; line: string }[] {
  if (!machine) {
    if (!/^[0-9]+\.[0-9]+\.[0-9]+$/.test(version)) return [];
    const file = `https://github.com/Invariant0x/hornhoof/releases/download/v${version}/hornhoof-${version}`;
    return [
      { system: "macOS / Linux", line: `curl -fsSL ${file}-$(uname | sed 's/Darwin/macos/;s/Linux/linux/')-$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/').sh | sh -s -- access allow` },
      // Run from a file: the installer ends with `exit`, which would close the window of a line run in place.
      { system: "Windows", line: `$f="$env:TEMP\\hornhoof.ps1"; Invoke-RestMethod "${file}-windows-$($env:PROCESSOR_ARCHITECTURE.ToLower()).ps1" -OutFile $f; powershell -ExecutionPolicy Bypass -File $f access allow` },
    ];
  }
  if (!server || !PRINT.test(server)) return [];
  const args = ["access", "allow", `hornhoof-node-${server.slice(0, 16)}`];
  return [false, true].flatMap((windows) => {
    const line = installerLine(installer, args, windows);
    return line ? [{ system: windows ? "Windows" : "macOS / Linux", line }] : [];
  });
}
