import { Fragment, useEffect, useState } from 'react';
import { createPortal } from 'react-dom';
import { ZoomBar } from '../../../apps/web/src/ui/canvas';
import { LogoMark } from '../../../apps/web/src/ui/icons';
import { SHELL_SECTIONS, SectionGlyph } from '../../../apps/web/src/ui/shell-glyphs';
import { useT } from '../../../apps/web/src/i18n';

const el = (id: string) => document.getElementById(id)!;
export type Camera = { zoom: (factor: number) => void; fit: () => void };
export function Navigation({
  options,
  camera,
  scale,
}: {
  options: { company: { name: string }; pack: { surface?: string } };
  camera: Camera;
  scale: number;
}) {
  const t = useT(),
    [hash, setHash] = useState(location.hash);
  useEffect(() => {
    const change = () => setHash(location.hash);
    window.addEventListener('hashchange', change);
    return () => window.removeEventListener('hashchange', change);
  }, []);
  const ready = (key: string) => key === 'map' || key === 'subscriptions';
  const current = hash === '#plans' ? 'subscriptions' : hash === '#settings' ? null : 'map';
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
          const props = {
            'data-section': key,
            'aria-label': t.shell.tabs[key],
            title: t.shell.tabs[key],
            className: current === key ? 'on' : '',
            'aria-current': current === key ? ('page' as const) : undefined,
          };
          return key === 'subscriptions' ? (
            <a key={key} {...props} href="#plans">
              {content}
            </a>
          ) : (
            <button
              key={key}
              {...props}
              id={key === 'map' ? 'map-home' : undefined}
              type="button"
              disabled={!ready(key)}
              onClick={() => {
                location.hash = 'scene';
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
          {rows.map((group, i) => (
            <Fragment key={i}>
              <hr className="am-sep" />
              {group.map(([key, label]) =>
                key === 'settings' ? (
                  <a className="mi" key={key} href="#settings">
                    {label}
                  </a>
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
