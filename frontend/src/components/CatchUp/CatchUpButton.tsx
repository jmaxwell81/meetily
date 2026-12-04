'use client';

import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ChevronDown, History } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useCatchUp } from '@/hooks/useCatchUp';
import {
  CATCH_UP_MAX_SECONDS, CATCH_UP_MIN_SECONDS, CATCH_UP_PRESETS, clampWindowSeconds, describeWindow,
  readSavedWindow, saveWindow, toCatchUpSegments,
} from '@/lib/catch-up';
import { CatchUpResult } from './CatchUpResult';

/** Live recording screen: summarize the last N seconds of the transcript. */
export function CatchUpButton() {
  const { transcripts } = useTranscripts();
  const { state, start, retry, dismiss } = useCatchUp();
  const [customOpen, setCustomOpen] = useState(false);
  const [custom, setCustom] = useState(() => String(readSavedWindow(globalThis.localStorage) ?? 90));
  const customSeconds = clampWindowSeconds(custom);

  const run = (seconds: number) => {
    // Snapshot now so Retry re-asks about the same moment's transcript tail.
    const segments = toCatchUpSegments(transcripts);
    void start(`Last ${describeWindow(seconds)}`, () => invoke<string>('api_catch_up', { segments, windowSecs: seconds }));
  };

  return (
    <div className="flex flex-col gap-2 w-full">
      <div className="flex justify-center">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button variant="outline" size="sm" title="Summarize the last few minutes of the live transcript" disabled={state.status === 'loading'}>
              <History />
              <span className="hidden md:inline">Catch me up</span>
              <ChevronDown className="h-3 w-3" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="center">
            {CATCH_UP_PRESETS.map(p => (
              <DropdownMenuItem key={p.seconds} onSelect={() => run(p.seconds)}>{p.label}</DropdownMenuItem>
            ))}
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => setCustomOpen(true)}>Custom (seconds)...</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      {customOpen && (
        <form
          className="flex items-center justify-center gap-2"
          onSubmit={e => {
            e.preventDefault();
            if (customSeconds === null) return;
            saveWindow(globalThis.localStorage, customSeconds);
            setCustomOpen(false);
            run(customSeconds);
          }}
        >
          <Input
            type="number" inputMode="numeric" className="h-8 w-24" aria-label="Seconds to catch up"
            min={CATCH_UP_MIN_SECONDS} max={CATCH_UP_MAX_SECONDS} value={custom}
            onChange={e => setCustom(e.target.value)}
          />
          <span className="text-xs text-gray-500">{CATCH_UP_MIN_SECONDS}-{CATCH_UP_MAX_SECONDS} s</span>
          <Button type="submit" size="sm" disabled={customSeconds === null}>Go</Button>
          <Button type="button" size="sm" variant="ghost" onClick={() => setCustomOpen(false)}>Cancel</Button>
        </form>
      )}
      <CatchUpResult state={state} onRetry={retry} onDismiss={dismiss} />
    </div>
  );
}
