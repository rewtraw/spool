<script lang="ts">
  // One thing Spool depends on: how it stands, and what puts it right when it does not work.
  import { api } from '../lib/api';
  import { act } from '../lib/state.svelte';
  import { TASKS } from '../lib/tasks';

  let { c, onrun }: { c: any; onrun?: () => void } = $props();
  const WORD: Record<string, string> = { good: 'Works', note: 'Worth knowing', bad: 'Needs putting right', todo: 'Not given yet', off: 'Not in use' };
  // A task goes by the name it has under Upkeep.
  const name = $derived(c.id.startsWith('task:') ? (TASKS.find((t) => t[0] === c.name)?.[1] ?? c.name.replace(/_/g, ' ').replace(/^./, (l: string) => l.toUpperCase())) : c.name);
  let running = $state(false);
  async function run(task: string) {
    running = true;
    await act(() => api.post(`/tasks/${task}`), 'Started');
    setTimeout(() => ((running = false), onrun?.()), 3000);
  }
  async function agree(fix: { path: string; question: string }) {
    if (!confirm(fix.question)) return;
    await act(() => api.post(fix.path), 'Done');
    onrun?.();
  }
</script>

<div class="check {c.state}">
  <span class="mark" role="img" aria-label={WORD[c.state]} title={WORD[c.state]}>{c.state === 'good' ? '✓' : c.state === 'off' ? '–' : '!'}</span>
  <div class="grow"><b>{name}</b><div class="line break">{c.line}</div></div>
  {#if c.fix?.go}<a class="btn small" href={c.fix.go.href} target={c.fix.go.href.startsWith('#') ? undefined : '_blank'} rel="noreferrer">{c.fix.go.label}</a>
  {:else if c.fix?.run}<button class="btn small" type="button" disabled={running} onclick={() => run(c.fix.run.task)}>{running ? 'Started' : c.fix.run.label}</button>
  {:else if c.fix?.ask}<button class="btn small" type="button" onclick={() => agree(c.fix.ask)}>{c.fix.ask.label}</button>{/if}
</div>

<style>
  .check {
    display: flex;
    align-items: center;
    gap: 13px;
    padding: 12px 15px;
    border-bottom: 1px solid var(--line);
  }
  .check:last-child {
    border-bottom: none;
  }
  b {
    font-weight: 600;
  }
  .line {
    color: var(--muted);
    font-size: 13.5px;
  }
  .mark {
    width: 22px;
    height: 22px;
    flex: none;
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 12px;
    font-weight: 700;
    color: var(--faint);
    background: var(--raised);
  }
  .good .mark {
    color: var(--ok);
    background: color-mix(in srgb, var(--ok) 16%, transparent);
  }
  .note .mark,
  .todo .mark {
    color: var(--warn);
    background: color-mix(in srgb, var(--warn) 16%, transparent);
  }
  .bad .mark {
    color: var(--bad);
    background: color-mix(in srgb, var(--bad) 17%, transparent);
  }
  .btn {
    flex: none;
  }
  @media (max-width: 760px) {
    .check {
      flex-wrap: wrap;
    }
    .check .grow {
      flex-basis: calc(100% - 40px);
    }
    .btn {
      margin-left: 35px;
    }
  }
</style>
