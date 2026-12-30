// The one line that fetches the installer of the project and runs it with words for it. Only checked values go in.

const HOST = "[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)*";
const PUBLIC_ORIGIN = new RegExp(`^https://${HOST}(?::([0-9]{1,5}))?$`);
/** A published address: https, a host name and a port, nothing that could break out of a command. */
export function validOrigin(origin: unknown): origin is string {
  if (typeof origin !== "string" || origin.length > 253) return false;
  const match = PUBLIC_ORIGIN.exec(origin);
  return !!match && (match[1] === undefined || (Number(match[1]) >= 1 && Number(match[1]) <= 65535));
}
/** An id of a server or the print of a key: 64 lower-case hex. */
export const PRINT = /^[0-9a-f]{64}$/;

/**
 * Where the installer of the release of `version` is fetched from, under the names the release publishes (`stack/kit`):
 * the part of a command for `sh`, which names the computer it runs on, and the one for PowerShell. Nothing for a
 * version that is not as it must be.
 */
export function releaseInstaller(version: unknown): { unix: string; windows: string } | undefined {
  if (typeof version !== "string" || !/^[0-9]+\.[0-9]+\.[0-9]+$/.test(version)) return;
  const file = `https://github.com/Invariant0x/hornhoof/releases/download/v${version}/hornhoof-${version}`;
  return {
    unix: `${file}-$(uname | sed 's/Darwin/macos/;s/Linux/linux/')-$(uname -m | sed 's/x86_64/amd64/;s/aarch64/arm64/').sh`,
    windows: `${file}-windows-$($env:PROCESSOR_ARCHITECTURE.ToLower()).ps1`,
  };
}

/** The request is anonymous; `args` go to the local launcher only, and the caller has checked each. */
export function installerLine(installer: unknown, args: unknown[], windows: boolean): string | undefined {
  if (!validOrigin(installer)) return;
  if (windows) {
    const quoted = args.map((part) => `'${part}'`).join(" ");
    return `& ([scriptblock]::Create((Invoke-RestMethod '${installer}/install.ps1'))) '${installer}' ${quoted}`;
  }
  return `curl -fsS '${installer}/install.sh' | bash -s -- '${installer}' ${args.join(" ")}`;
}
