import workspaceRoutes from '../ui/workspace-routes.json';
import { Fragment, useState } from 'react';
import { createPortal } from 'react-dom';
import { ZoomBar } from '../../../apps/web/src/ui/canvas';
import { LogoMark } from '../../../apps/web/src/ui/icons';
import { SHELL_SECTIONS, SectionGlyph } from '../../../apps/web/src/ui/shell-glyphs';
import { useT } from '../../../apps/web/src/i18n';

const el = (id: string) => document.getElementById(id)!;
const destinations: Readonly<Partial<Record<(typeof SHELL_SECTIONS)[number], string>>> = workspaceRoutes;
export type Camera = { zoom: (factor: number) => void; fit: () => void };
export function Navigation({
  options,
  camera,
  scale,
}: {
  options: {
    page: string;
    remote?: boolean;
    company: { name: string };
    pack: { surface?: string };
    labels: Record<string, string>;
    logout: () => Promise<void>;
  };
  camera: Camera;
  scale: number;
}) {
  const t = useT();
  const [pending, setPending] = useState(false);
  const [failed, setFailed] = useState(false);
  const rows = [
    [
      ['contact', t.firstContact.title],
      ['settings', t.settings.menu],
    ],
    [
      ['improvements', t.shell.tabs.improvements],
      ['versions', t.updates.menu],
    ],
    [
      ['about', t.about.menu],
      ['logout', t.shell.logOut],
    ],
  ];
  return (
    <>
      {createPortal(<LogoMark />, el('game-brand'))}
      {createPortal(<ZoomBar k={scale} onFit={camera.fit} onZoom={camera.zoom} />, el('game-camera'))}
      {createPortal(
        SHELL_SECTIONS.map((key) => {
          const content = (
            <>
              <SectionGlyph section={key} egypt={options.pack.surface === 'papyrus'} />
              <span>{t.shell.tabs[key]}</span>
            </>
          );
          const target = destinations[key];
          const active = target === options.page;
          const props = {
            'data-section': key,
            'aria-label': t.shell.tabs[key],
            title: t.shell.tabs[key],
            className: active ? 'on' : '',
            'aria-current': active ? ('page' as const) : undefined,
          };
          return key === 'subscriptions' && !options.remote ? (
            <a key={key} {...props} href={'#' + target}>
              {content}
            </a>
          ) : (
            <button
              key={key}
              {...props}
              id={key === 'map' ? 'map-home' : undefined}
              type="button"
              disabled={!target || (key === 'subscriptions' && options.remote)}
              onClick={() => {
                if (target) location.hash = target;
              }}
            >
              {content}
            </button>
          );
        }),
        el('game-sections'),
      )}
      {createPortal(
        <>
          <div className="am-head">
            <b>{options.company.name}</b>
            <span className="menu-version">{el('version-mark').textContent}</span>
          </div>
          {failed && (
            <div className="alert" role="alert">
              {options.labels.logoutError}
            </div>
          )}
          {rows.map((group, i) => (
            <Fragment key={i}>
              <hr className="am-sep" />
              {group.map(([key, label]) =>
                key === 'settings' ? (
                  <a className="mi" key={key} href={'#' + workspaceRoutes.settings}>
                    {label}
                  </a>
                ) : key === 'logout' && options.remote ? (
                  <button
                    className="mi"
                    key={key}
                    type="button"
                    disabled={pending}
                    onClick={() => {
                      if (pending) return;
                      setPending(true);
                      setFailed(false);
                      void options
                        .logout()
                        .then(() => location.replace('/'))
                        .catch(() => setFailed(true))
                        .finally(() => setPending(false));
                    }}
                  >
                    {label}
                  </button>
                ) : (
                  <button type="button" key={key} className="mi" disabled>
                    {label}
                  </button>
                ),
              )}
            </Fragment>
          ))}
        </>,
        el('account-menu'),
      )}
    </>
  );
}
