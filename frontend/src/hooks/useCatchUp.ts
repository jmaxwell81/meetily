import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

export type CatchUpState =
  | { status: 'idle' }
  | { status: 'loading'; label: string }
  | { status: 'done'; label: string; text: string }
  | { status: 'error'; label: string; message: string };

/** One catch-up at a time; `run` is the call to repeat on Retry. */
export function useCatchUp() {
  const [state, setState] = useState<CatchUpState>({ status: 'idle' });
  const lastRun = useRef<(() => Promise<string>) | null>(null);
  const lastLabel = useRef('');
  const busy = useRef(false);

  const start = useCallback(async (label: string, run: () => Promise<string>) => {
    if (busy.current) return;
    busy.current = true;
    lastRun.current = run;
    lastLabel.current = label;
    setState({ status: 'loading', label });
    try {
      const text = await run();
      setState(prev => (prev.status === 'loading' ? { status: 'done', label, text } : prev));
    } catch (e) {
      const message = typeof e === 'string' ? e : e instanceof Error ? e.message : 'Catch-up failed';
      setState(prev => (prev.status === 'loading' ? { status: 'error', label, message } : prev));
    } finally {
      busy.current = false;
    }
  }, []);

  const retry = useCallback(() => {
    if (lastRun.current) void start(lastLabel.current, lastRun.current);
  }, [start]);

  const dismiss = useCallback(() => {
    setState(prev => {
      if (prev.status === 'loading') void invoke('api_catch_up_cancel').catch(() => {});
      return { status: 'idle' };
    });
  }, []);

  // Leaving the screen must not leave a request running.
  useEffect(() => () => { if (busy.current) void invoke('api_catch_up_cancel').catch(() => {}); }, []);

  return { state, start, retry, dismiss };
}
