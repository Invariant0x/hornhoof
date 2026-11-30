import { render } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { LanguageProvider } from '../src/i18n';
import { ModelLine } from '../src/ui/ModelLine';

afterEach(() => localStorage.clear());

it.each([
  ['en', 'Claude Opus 5.5, high effort', 'Default, medium effort'],
  ['ru', 'Claude Opus 5.5, высокое усилие', 'По умолчанию, среднее усилие'],
])('names the model and its effort in words, and the Default for an empty model, in %s', (language, named, empty) => {
  localStorage.setItem('hh-lang', language);
  const view = render(<LanguageProvider><ModelLine shown={{ provider: 'claude', model: 'claude-opus-5-5', modelName: 'Claude Opus 5.5', effort: 'high' }} /></LanguageProvider>);
  expect(view.container.querySelector('.model-line')?.textContent).toBe(named);
  view.rerender(<LanguageProvider><ModelLine shown={{ provider: 'claude', model: '', modelName: null, effort: 'medium' }} /></LanguageProvider>);
  expect(view.container.querySelector('.model-line')?.textContent).toBe(empty);
});
