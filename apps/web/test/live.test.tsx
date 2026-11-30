import { act, render, screen } from '@testing-library/react';
import { useEffect, useLayoutEffect, useState } from 'react';
import { describe, expect, it, onTestFinished, vi } from 'vitest';
import { connection } from '../src/connection';
import { keepStream, useStream } from '../src/live';
import { fakeStream } from './fake-stream';
import { tabSeen } from './tab-seen';

function Listener({ onMessage }: { onMessage: (m: unknown) => void }) {
  useStream(onMessage);
  return null;
}

/* A listener that reads the newest word, and a sibling after it that gets a message the moment the word changes:
   after the screen shows it, before React's passive effects run. */
function Handler({ word, heard }: { word: string; heard: (word: string, m: unknown) => void }) {
  useStream(m => heard(word, m));
  return <p>{word}</p>;
}

function Arrives({ word, fire }: { word: string; fire: () => void }) {
  useLayoutEffect(() => {
    if (word === 'ready') fire();
  }, [word, fire]);
  return null;
}

function Late({ heard, fire }: { heard: (word: string, m: unknown) => void; fire: () => void }) {
  const [word, setWord] = useState('waiting');
  useEffect(() => {
    void Promise.resolve().then(() => setWord('ready'));
  }, []);
  return (
    <>
      <Handler word={word} heard={heard} />
      <Arrives word={word} fire={fire} />
    </>
  );
}

function Keeper() {
  useEffect(keepStream, []);
  return null;
}

/* A hidden tab holds none of the few connections a browser keeps to one address over HTTP/1.1, where a stream of each
   open tab would leave none for the requests (#2262). */
describe('the stream of a hidden tab', () => {
  it('closes while the tab is hidden, and opens again once it is seen, saying it came back', () => {
    const stream = fakeStream();
    const see = tabSeen();
    const heard = vi.fn();
    render(<Listener onMessage={heard} />);
    act(() => stream.sources()[0]!.fire('open'));
    see('hidden');
    expect(stream.sources()[0]!.closed).toBe(true);
    expect(stream.sources()).toHaveLength(1);
    see('visible');
    expect(stream.sources()).toHaveLength(2);
    expect(heard).not.toHaveBeenCalled();
    act(() => stream.sources()[1]!.fire('open'));
    expect(heard).toHaveBeenCalledExactlyOnceWith({ type: 'reconnected' });
  });

  it('is not opened for a tab that loads hidden until it is seen, and then says it came back', () => {
    const stream = fakeStream();
    const see = tabSeen('hidden');
    const heard = vi.fn();
    render(<Listener onMessage={heard} />);
    expect(stream.sources()).toHaveLength(0);
    see('visible');
    expect(stream.sources()).toHaveLength(1);
    act(() => stream.sources()[0]!.fire('open'));
    expect(heard).toHaveBeenCalledExactlyOnceWith({ type: 'reconnected' });
  });

  it('gives up its wait to open a broken stream again', async () => {
    vi.useFakeTimers();
    onTestFinished(() => { vi.useRealTimers(); });
    vi.stubGlobal('fetch', vi.fn(async () => new Response('{"build":"b1"}')));
    const stream = fakeStream();
    const see = tabSeen();
    render(<Listener onMessage={() => {}} />);
    act(() => {
      stream.sources()[0]!.readyState = 2;
      stream.sources()[0]!.fire('error');
    });
    see('hidden');
    await act(async () => void (await vi.advanceTimersByTimeAsync(60_000)));
    expect(stream.sources()).toHaveLength(1);
  });

  it('stays open while something asked to keep it, and closes once that is gone', () => {
    const stream = fakeStream();
    const see = tabSeen();
    const heard = vi.fn();
    const { rerender } = render(<><Listener onMessage={heard} /><Keeper /></>);
    see('hidden');
    expect(stream.sources()[0]!.closed).toBe(false);
    stream.send({ type: 'org' });
    expect(heard).toHaveBeenCalledWith({ type: 'org' });
    rerender(<><Listener onMessage={heard} /></>);
    expect(stream.sources()[0]!.closed).toBe(true);
    expect(stream.sources()).toHaveLength(1);
  });
});

/* A stream that opens is the server's own answer: the layer over the page goes then, not at the next look, which by
   then may be ten seconds away. */
describe('the stream that opens again while the server was said away', () => {
  it('takes the layer off at once without another look, and the screens read anew once', async () => {
    vi.useFakeTimers();
    connection.reset();
    onTestFinished(() => {
      connection.reset();
      vi.useRealTimers();
    });
    const looked = vi.fn(async () => {
      throw new TypeError('Failed to fetch');
    });
    vi.stubGlobal('fetch', looked);
    const stream = fakeStream();
    tabSeen();
    const heard = vi.fn();
    render(<Listener onMessage={heard} />);
    act(() => stream.sources()[0]!.fire('open'));
    act(() => stream.sources()[0]!.fire('error'));
    await act(async () => void (await vi.advanceTimersByTimeAsync(1_000)));
    expect(connection.snapshot().away).toBe('lost');
    const looks = looked.mock.calls.length;
    act(() => stream.sources()[0]!.fire('open'));
    expect(connection.snapshot().away).toBeNull();
    await act(async () => void (await vi.advanceTimersByTimeAsync(60_000)));
    expect(looked.mock.calls.length).toBe(looks);
    expect(heard).toHaveBeenCalledExactlyOnceWith({ type: 'reconnected' });
  });
});

describe('useStream', () => {
  it('hands a message to the handler of the newest render, even right after it shows', async () => {
    const stream = fakeStream();
    const heard = vi.fn();
    render(<Late heard={heard} fire={() => stream.sources()[0]!.fire('message', { type: 'org' })} />);
    await screen.findByText('ready');
    expect(heard).toHaveBeenCalledWith('ready', { type: 'org' });
  });

  it('shares one stream between everyone who listens on the page', () => {
    const stream = fakeStream();
    const a = vi.fn();
    const b = vi.fn();
    const { unmount } = render(
      <>
        <Listener onMessage={a} />
        <Listener onMessage={b} />
      </>,
    );
    expect(stream.sources()).toHaveLength(1);
    expect(stream.sources()[0]!.url).toBe('/api/stream');
    stream.send({ type: 'working', working: 2 });
    expect(a).toHaveBeenCalledWith({ type: 'working', working: 2 });
    expect(b).toHaveBeenCalledWith({ type: 'working', working: 2 });
    unmount();
    expect(stream.sources()[0]!.closed).toBe(true);
  });

  it('says when the stream came back after a break, so listeners catch up', () => {
    const stream = fakeStream();
    const heard = vi.fn();
    render(<Listener onMessage={heard} />);
    const source = stream.sources()[0]!;
    act(() => source.fire('open'));
    expect(heard).not.toHaveBeenCalled();
    act(() => {
      source.fire('error');
      source.fire('open');
    });
    expect(heard).toHaveBeenCalledWith({ type: 'reconnected' });
  });

  it('opens the stream again at once, not at its own wait, when the server answers after it was away', async () => {
    vi.useFakeTimers();
    try {
      const stream = fakeStream();
      const heard = vi.fn();
      const refused = new TypeError('Failed to fetch');
      vi.stubGlobal('fetch', vi.fn<() => Promise<Response>>().mockRejectedValueOnce(refused).mockRejectedValueOnce(refused).mockResolvedValue(new Response('{"build":"b1"}')));
      const { unmount } = render(<Listener onMessage={heard} />);
      act(() => {
        stream.sources()[0]!.readyState = 2;
        stream.sources()[0]!.fire('error');
      });
      /* Two looks at the server fail: it is away, and the stream is closed for good until it opens again. */
      await act(async () => void (await vi.advanceTimersByTimeAsync(0)));
      await act(async () => {
        connection.tryNow();
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(connection.snapshot().away).toBe('lost');
      expect(stream.sources()).toHaveLength(1);
      /* The next look answers, well before the stream's own second. */
      await act(async () => {
        connection.tryNow();
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(connection.snapshot().away).toBeNull();
      expect(stream.sources()).toHaveLength(2);
      expect(heard).toHaveBeenCalledWith({ type: 'reconnected' });
      unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it('opens a new stream when the browser gives up on the old one, and says it came back', () => {
    vi.useFakeTimers();
    try {
      const stream = fakeStream();
      const heard = vi.fn();
      render(<Listener onMessage={heard} />);
      const first = stream.sources()[0]!;
      act(() => {
        first.readyState = 2;
        first.fire('error');
      });
      act(() => { vi.advanceTimersByTime(1000); });
      expect(first.closed).toBe(true);
      expect(stream.sources()).toHaveLength(2);
      act(() => stream.sources()[1]!.fire('open'));
      expect(heard).toHaveBeenCalledWith({ type: 'reconnected' });
    } finally {
      vi.useRealTimers();
    }
  });
});
