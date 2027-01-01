import { PRINT, installerLine, releaseInstaller } from "#api";

/** Where a joined computer's launcher comes from, as the fleet tells it. */
export type Installation = { server?: string; installer?: string };

/**
 * What a person runs on a computer where no window came, whole: it renews the launcher and gives the yes. `machine` is
 * empty for the ship's own computer, which takes the installer of the release of the ship's `version`; a joined one is
 * told which installation by the id of the ship. `instance` is the name the ship was installed under: the launcher
 * acts on the default one unless the line says another. Nothing while what would stand in the line is not as it must be.
 */
export function commands(machine: string, { server, installer }: Installation, version: string, instance = ""): { system: string; line: string }[] {
  if (!machine) {
    const file = releaseInstaller(version);
    if (!file) return [];
    const named = instance !== "trading" && /^[a-z][a-z0-9-]{0,31}$/.test(instance) ? ` hornhoof-${instance}` : "";
    return [
      { system: "macOS / Linux", line: `curl -fsSL ${file.unix} | sh -s -- access allow${named}` },
      // Run from a file: the installer ends with `exit`, which would close the window of a line run in place.
      { system: "Windows", line: `$f="$env:TEMP\\hornhoof.ps1"; Invoke-RestMethod "${file.windows}" -OutFile $f; powershell -ExecutionPolicy Bypass -File $f access allow${named}` },
    ];
  }
  if (!server || !PRINT.test(server)) return [];
  const args = ["access", "allow", `hornhoof-node-${server.slice(0, 16)}`];
  return [false, true].flatMap((windows) => {
    const line = installerLine(installer, args, windows);
    return line ? [{ system: windows ? "Windows" : "macOS / Linux", line }] : [];
  });
}
