<script lang="ts">
  // Everything Spool depends on, and whether it works. What does not is first, with what puts
  // it right beside it.
  import { api } from '../lib/api';
  import { app, act, loadStatus } from '../lib/state.svelte';
  import { ago } from '../lib/format';
  import HealthLine from '../components/HealthLine.svelte';

  let report = $state<any>(null);
  let trying = $state(false);
  async function load() {
    report = await api.get('/health').catch(() => report);
    loadStatus();
  }
  $effect(() => {
    app.tick;
    load();
  });
  $effect(() => {
    const t = setInterval(() => !document.hidden && !trying && load(), 30000);
    return () => clearInterval(t);
  });
  async function tryAll() {
    trying = true;
    report = (await act(() => api.post('/health/check'), 'Everything was tried')) ?? report;
    loadStatus();
    trying = false;
  }
  const checks = $derived<any[]>(report?.checks ?? []);
  const wrong = $derived(checks.filter((c) => c.state === 'bad' || c.state === 'todo'));
  const notes = $derived(checks.filter((c) => c.state === 'note'));
  const rest = $derived(checks.filter((c) => c.state === 'good' || c.state === 'off'));
  const areas = $derived([...new Set(rest.map((c) => c.area))].map((a) => [a, rest.filter((c) => c.area === a)] as const));
  const verdict = $derived(!report ? 'Looking…' : wrong.length ? `${wrong.length} ${wrong.length === 1 ? 'thing needs' : 'things need'} putting right` : app.status?.paused ? 'Everything works. Spool is paused.' : 'Everything works');
</script>

<header class="head">
  <div class="grow">
    <h1>Health</h1>
    <p class="verdict" class:bad={wrong.length}>{verdict}{#if report?.at}<span class="when">{" · looked "}{ago(report.at)}</span>{/if}</p>
  </div>
  <button class="btn" type="button" disabled={trying} onclick={tryAll} title="Signs in to each provider and asks each indexer, which counts as one search there">{trying ? 'Trying everything…' : 'Try everything now'}</button>
</header>

{#if wrong.length}
  <section><div class="section-title">To put right</div><div class="card">{#each wrong as c (c.id)}<HealthLine {c} onrun={load} />{/each}</div></section>
{/if}
{#if notes.length}
  <section><div class="section-title">Worth knowing</div><div class="card">{#each notes as c (c.id)}<HealthLine {c} onrun={load} />{/each}</div></section>
{/if}
{#each areas as [area, list] (area)}
  <section><div class="section-title">{area}</div><div class="card">{#each list as c (c.id)}<HealthLine {c} onrun={load} />{/each}</div></section>
{/each}

<style>
  .head {
    display: flex;
    align-items: flex-start;
    gap: 14px 20px;
    flex-wrap: wrap;
  }
  .verdict {
    margin: 4px 0 0;
    color: var(--ok);
    font-weight: 550;
  }
  .verdict.bad {
    color: var(--bad);
  }
  .when {
    color: var(--faint);
    font-size: 13.5px;
    font-weight: 400;
  }
  section {
    margin-top: 26px;
    display: grid;
    gap: 10px;
    max-width: 860px;
  }
</style>
