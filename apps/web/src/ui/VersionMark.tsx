import './version-mark.css';
import { useEffect, useState } from 'react';
import { api } from '../api';
import { version as builtVersion } from '../../package.json';

export type Version = { version: string; commit?: string };
type VersionState = { version: Version | null; failed: boolean };

/* One source for loading the running build, including the smaller authenticated About response. */
export function useVersionState(path: string): VersionState {
  const [state, setState] = useState<VersionState>({ version: null, failed: false });
  useEffect(() => {
    let live = true;
    api.get<Version>(path).then(
      version => live && setState({ version, failed: false }),
      () => live && setState({ version: null, failed: true }),
    );
    return () => {
      live = false;
    };
  }, [path]);
  return state;
}

/* The running build, asked once; null until it answers or when it cannot. */
export function useVersion(): Version | null {
  return useVersionState('/api/version').version;
}

const shortCommit = (commit?: string) => commit?.slice(0, 7) || '?';
export const versionText = ({ version, commit }: Version) => `${version} (${shortCommit(commit)})`;
export const buildText = (build: Version & { tag: string }) => versionText({ version: build.version || build.tag, commit: build.commit });

/* Mounted once by the application shell, alongside its screen and modal layers. */
export function VersionMark() {
  const version = useVersion();
  return <bdi className="version-mark" dir="ltr">{version?.version ?? builtVersion}</bdi>;
}
