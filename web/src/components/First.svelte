<script lang="ts">
  // The first film or series: chosen here, then followed from the search for it to the
  // library, with why the release was taken. It shows what Spool does better than telling.
  import { api, type Title } from '../lib/api';
  import { app, act, loadTitles } from '../lib/state.svelte';
  import Poster from './Poster.svelte';
  import JobLine from './JobLine.svelte';

  let { title }: { title?: Title } = $props();
  let query = $state('');
  let found = $state<any[]>([]);
  let busy = $state(false);
  let error = $state('');
  async function find() {
    if (!query.trim()) return;
    busy = true;
    error = '';
    try {
      const r = await api.get<{ movies: any[]; series: any[] }>(`/lookup/all?q=${encodeURIComponent(query.trim())}`);
      found = [...r.movies.slice(0, 4), ...r.series.slice(0, 4)];
      if (!found.length) error = 'Nothing goes by that name.';
    } catch (e: any) {
      error = e.message;
    }
    busy = false;
  }
  async function add(t: any) {
    busy = true;
    const profile_id = (t.kind === 'movie' ? app.status?.default_movie_profile : app.status?.default_series_profile) || app.profiles.find((p) => p.kind === (t.kind === 'movie' ? 'movie' : 'tv'))?.id;
    if (await act(() => api.post('/titles', { kind: t.kind, tmdb_id: t.tmdb_id, tvmaze_id: t.tvmaze_id, profile_id, monitored: true, search: true }))) await loadTitles();
    busy = false;
  }

  // ---- following it
  let full = $state<any>(null);
  $effect(() => {
    if (!title) return;
    app.titleTick[title.id];
    app.tick;
    api.get(`/titles/${title.id}`).then((r) => (full = r)).catch(() => {});
  });
  const taken = $derived((full?.acquisitions ?? [])[0]);
  const have = $derived(title && (title.kind === 'movie' ? title.file_count > 0 : title.episodes_have > 0));
  const looked = $derived((full?.decisions ?? []).length);
  const steps = $derived([
    { label: 'Looked for', done: !!taken || !!looked || !!have, say: looked ? `${looked} ${looked === 1 ? 'release' : 'releases'} found and judged` : full?.last_search_at ? 'Nothing posted yet that the indexers know of. Spool looks again by itself.' : 'Asking the indexers' },
    { label: 'Chosen', done: !!taken || !!have, say: taken ? taken.reason || taken.release.title : looked ? 'None of them will do yet. Spool keeps looking.' : '' },
    { label: 'Downloaded', done: !!have || ['importing', 'imported'].includes(taken?.state), say: '' },
    { label: 'In the library', done: !!have, say: have ? 'Checked, named and filed' : '' },
  ]);
</script>

<section>
  {#if !title}
    <div class="card first">
      <h2>What would you like to watch?</h2>
      <p class="muted">Choose a first film or series, and see Spool find it.</p>
      <form class="row" onsubmit={(e) => { e.preventDefault(); find(); }}>
        <input class="input grow" bind:value={query} placeholder="A film or a series" aria-label="A film or a series" />
        <button class="btn primary" disabled={busy || !query.trim()}>{busy ? 'Looking…' : 'Find it'}</button>
      </form>
      {#if error}<p class="muted">{error}</p>{/if}
      {#if found.length}
        <div class="shelf">
          {#each found as t}
            <button type="button" disabled={busy} onclick={() => add(t)}>
              <Poster src={t.poster} title={t.title} kind={t.kind} />
              <span class="truncate name">{t.title}</span>
              <span class="faint small">{[t.year || '', t.kind === 'movie' ? 'Film' : 'Series'].filter(Boolean).join(' · ')}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {:else}
    <div class="card first follow">
      <a class="thumb" href="#/title/{title.id}"><Poster src={title.poster_small ?? title.poster} title={title.title} kind={title.kind} /></a>
      <div class="grow">
        <h2>{title.title}</h2>
        <ol>
          {#each steps as s, i}
            {@const now = !s.done && (i === 0 || steps[i - 1].done)}
            <li class:done={s.done} class:now>
              <span class="dot" aria-hidden="true">{s.done ? '✓' : ''}</span>
              <div class="grow">
                <b>{s.label}</b>
                {#if (s.done || now) && s.say}<div class="muted small break">{s.say}</div>{/if}
                {#if now && s.label === 'Downloaded' && taken}<JobLine job={app.jobs[taken.job_id]} state={taken.state} error={taken.error} size={taken.release.size} />{/if}
              </div>
            </li>
          {/each}
        </ol>
        {#if have}<p class="muted small">Add more under <a href="#/discover">Discover</a>. To watch on a television, turn on players under <a href="#/settings/people">Settings, People</a>.</p>{/if}
      </div>
    </div>
  {/if}
</section>

<style>
  .first {
    padding: 20px;
    display: grid;
    gap: 13px;
    max-width: 780px;
  }
  .follow {
    grid-template-columns: 104px minmax(0, 1fr);
    gap: 20px;
  }
  h2 {
    margin: 0;
    font: 600 22px/1.2 var(--serif);
  }
  p {
    margin: 0;
  }
  p a {
    color: var(--accent);
    font-weight: 550;
  }
  .shelf {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(118px, 1fr));
    gap: 16px 14px;
  }
  .shelf button {
    display: grid;
    gap: 4px;
    min-width: 0;
    padding: 0;
    background: none;
    border: 0;
    text-align: left;
    align-content: start;
    color: var(--text);
  }
  .name {
    font-weight: 550;
    font-size: 13.5px;
  }
  ol {
    list-style: none;
    margin: 14px 0;
    padding: 0;
    display: grid;
    gap: 12px;
  }
  li {
    display: flex;
    gap: 12px;
    color: var(--faint);
  }
  li.done,
  li.now {
    color: var(--text);
  }
  li b {
    font-weight: 600;
  }
  .dot {
    width: 20px;
    height: 20px;
    flex: none;
    border: 1.5px solid var(--line);
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 11px;
    font-weight: 700;
  }
  li.done .dot {
    border-color: transparent;
    background: color-mix(in srgb, var(--ok) 18%, transparent);
    color: var(--ok);
  }
  li.now .dot {
    border-color: var(--accent);
  }
</style>
