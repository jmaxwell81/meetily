import { Loader2 } from 'lucide-react';
import { Button } from '@/components/ui/button';
import type { CatchUpState } from '@/hooks/useCatchUp';

export function CatchUpResult({ state, onRetry, onDismiss }: {
  state: CatchUpState;
  onRetry: () => void;
  onDismiss: () => void;
}) {
  if (state.status === 'idle') return null;
  return (
    <div role="status" className="rounded-md border border-gray-200 bg-gray-50 p-3 text-sm text-gray-800">
      <div className="mb-2 text-xs font-medium text-gray-500">{state.label}</div>
      {state.status === 'loading' && (
        <div className="flex items-center gap-2"><Loader2 className="h-4 w-4 animate-spin" />Catching you up...</div>
      )}
      {state.status === 'done' && <div className="whitespace-pre-wrap">{state.text}</div>}
      {state.status === 'error' && <div className="text-red-700">{state.message}</div>}
      <div className="mt-3 flex gap-2">
        {state.status === 'done' && (
          <Button size="sm" variant="outline" onClick={() => void navigator.clipboard?.writeText(state.text)}>Copy</Button>
        )}
        {state.status === 'error' && <Button size="sm" variant="outline" onClick={onRetry}>Retry</Button>}
        <Button size="sm" variant="ghost" onClick={onDismiss}>Dismiss</Button>
      </div>
    </div>
  );
}
