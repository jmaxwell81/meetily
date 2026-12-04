'use client';

import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { useCatchUp } from '@/hooks/useCatchUp';
import { formatClock, parseTimeInput } from '@/lib/catch-up';
import { CatchUpResult } from './CatchUpResult';

/** Finished meeting: summarize a from/to range (seconds or mm:ss). Read-only. */
export function SummarizeRange({ meetingId }: { meetingId: string }) {
  const { state, start, retry, dismiss } = useCatchUp();
  const [open, setOpen] = useState(false);
  const [from, setFrom] = useState('0:00');
  const [to, setTo] = useState('5:00');
  const f = parseTimeInput(from);
  const t = parseTimeInput(to);
  const valid = f !== null && t !== null && t > f;

  return (
    <div className="mt-3 flex flex-col gap-2">
      <Button variant="outline" size="sm" className="self-center" onClick={() => setOpen(o => !o)}>
        Summarize a time range
      </Button>
      {open && (
        <form
          className="flex flex-wrap items-center justify-center gap-2"
          onSubmit={e => {
            e.preventDefault();
            if (!valid) return;
            void start(`${formatClock(f)} to ${formatClock(t)}`, () =>
              invoke<string>('api_catch_up_range', { meetingId, fromSecs: f, toSecs: t }));
          }}
        >
          <Input className="h-8 w-20" aria-label="From (seconds or mm:ss)" value={from} onChange={e => setFrom(e.target.value)} />
          <span className="text-xs text-gray-500">to</span>
          <Input className="h-8 w-20" aria-label="To (seconds or mm:ss)" value={to} onChange={e => setTo(e.target.value)} />
          <Button type="submit" size="sm" disabled={!valid || state.status === 'loading'}>Summarize</Button>
        </form>
      )}
      <CatchUpResult state={state} onRetry={retry} onDismiss={dismiss} />
    </div>
  );
}
