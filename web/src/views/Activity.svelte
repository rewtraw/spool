<script lang="ts">
  import { api } from '../lib/api';
  import { app, act, route, go, toast } from '../lib/state.svelte';
  import { ago, bytes, duration, pct, qualityName, STATE_LABEL } from '../lib/format';
  import JobLine from '../components/JobLine.svelte';
  import '../lib/panes.css';
  import Deleted from './activity/Deleted.svelte';
  import Space from './activity/Space.svelte';
  import Upkeep from './activity/Upkeep.svelte';

  const tab = $derived(route.arg || 'queue');
  let data = $state<any>({ items: [], downloads: [], paused: false });
  let history = $state<any[]>([]);
  let blocklist = $state<any[]>([]);
  let loaded = $state(false);

  async function load() {
    if (tab === 'queue') data = await api.get('/activity').catch(() => data);
    if (tab === 'history') history = await api.get('/history?limit=300').catch(() => []);
    if (tab === 'blocklist') blocklist = await api.get('/blocklist').catch(() => []);
    loaded = true;
  }

  $effect(() => {
    app.tick;
    tab;
    load();
  });

  // ---- titles being moved to another location
  const moves = $derived(data.moves ?? { now: null, waiting: [] });
  const moving = $derived(!!moves.now || moves.waiting.length > 0);
  // A move sends no events as it goes, so the page asks again while one is under way.
  $effect(() => {
    if (tab !== 'queue' || !moving) return;
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  });
  /** Take one waiting title, or all of them, out of the line. The move under way finishes. */
  async function cancelMoves(id?: number) {
    await act(() => api.post('/titles/move/cancel', id ? { ids: [id] } : {}), id ? 'Taken out of the line. It stays where it is.' : 'The waiting moves are cancelled. Those titles stay where they are.');
    load();
  }
  // ---- compact versions being made
  const compact = $derived(data.compact ?? { now: [], waiting: [], waiting_count: 0, here: '', held: false });
  const encoding = $derived(compact.now.length > 0 || compact.waiting_count > 0);
  $effect(() => {
    if (tab !== 'queue' || !encoding || moving) return;
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  });
  const named = (c: any) => `${c.title ?? 'Unknown title'}${c.episode ? ` ${c.episode}` : ''}`;
  async function cancelCompact(c?: any) {
    if (c && compact.now.some((n: any) => n.file_id === c.file_id) && !confirm(`Stop making the compact version of ${named(c)}? What has been made of it so far is thrown away.`)) return;
    await act(() => api.post('/compact/cancel', c ? { file_ids: [c.file_id] } : {}), c ? 'Cancelled' : 'The waiting compact versions are cancelled');
    load();
  }
  /** Call off the move under way. What was copied is removed and the title stays where it was. */
  async function stopMove(m: any) {
    if (!confirm(`Cancel the move of ${m.title ?? 'this title'}? What has been copied so far is removed, and it stays where it is.`)) return;
    await act(() => api.post('/titles/move/cancel', { ids: [m.title_id] }), 'Stopping the move');
    load();
  }
  // How fast the copy is going, from what was counted the last time it was asked.
  let seen: { id: number; done: number; at: number } | null = null;
  let moveSpeed = $state(0);
  $effect(() => {
    const m = moves.now;
    const at = Date.now();
    if (!m?.total) {
      seen = null;
      moveSpeed = 0;
      return;
    }
    if (seen && seen.id === m.title_id && at - seen.at >= 1000 && m.done >= seen.done) {
      const rate = ((m.done - seen.done) * 1000) / (at - seen.at);
      moveSpeed = moveSpeed > 0 ? moveSpeed * 0.5 + rate * 0.5 : rate;
    } else if (!seen || seen.id !== m.title_id) moveSpeed = 0;
    if (!seen || seen.id !== m.title_id || at - seen.at >= 1000) seen = { id: m.title_id, done: m.done, at };
  });

  const live = (i: any) => app.jobs[i.acquisition.job_id] ?? i.job;
  const queue = $derived(data.items.filter((i: any) => ['downloading', 'importing', 'import_blocked'].includes(i.acquisition.state)));
  const recent = $derived(data.items.filter((i: any) => !['downloading', 'importing', 'import_blocked'].includes(i.acquisition.state)).slice(0, 25));
  const totalSpeed = $derived(Object.values(app.jobs).reduce((s, j) => s + (j.state === 'downloading' ? j.speed : 0), 0));
  // The whole queue at a glance: how much there is, how much has arrived, and when it will be done.
  const totals = $derived.by(() => {
    let total = 0, done = 0, waiting = 0, count = 0;
    // Downloads that finished during this run stay counted, so the bar fills instead of slipping back.
    let arrived = data.finished?.count ?? 0;
    total += data.finished?.bytes ?? 0;
    done += data.finished?.bytes ?? 0;
    for (const i of queue) {
      const j = live(i);
      const size = j?.total_bytes || i.acquisition.release.size || 0;
      if (i.acquisition.state !== 'downloading') {
        total += size;
        done += size;
        arrived++;
        continue;
      }
      const finishedDownloading = j && !['queued', 'downloading', 'paused'].includes(j.state);
      total += size;
      done += finishedDownloading ? size : Math.min(j?.done_bytes ?? 0, size);
      if (j?.state === 'paused') waiting++;
      count++;
    }
    // Downloads no title is waiting on, albums among them.
    for (const o of data.downloads ?? []) {
      const j = app.jobs[o.id] ?? o;
      const size = j.total_bytes || 0;
      total += size;
      if (!['queued', 'downloading', 'paused'].includes(j.state)) {
        done += size;
        arrived++;
        continue;
      }
      done += Math.min(j.done_bytes ?? 0, size);
      if (j.state === 'paused') waiting++;
      count++;
    }
    const left = total - done;
    return { total, done, left, waiting, count, arrived, eta: totalSpeed > 0 && left > 0 ? left / totalSpeed : null };
  });

  async function action(id: number, a: string, msg?: string) {
    await act(() => api.post(`/activity/${id}/${a}`), msg);
    load();
  }
  // ---- acting on several downloads at once
  let picked = $state<Record<number, boolean>>({});
  const chosen = $derived(queue.filter((i: any) => picked[i.acquisition.id]));
  const allPicked = $derived(queue.length > 0 && queue.every((i: any) => picked[i.acquisition.id]));
  function pickAll() {
    const on = !allPicked;
    picked = {};
    if (on) for (const i of queue) picked[i.acquisition.id] = true;
  }
  async function bulk(a: string, label: string, ask?: string) {
    const items = chosen.filter((i: any) => {
      const s = live(i)?.state;
      if (a === 'pause') return i.acquisition.state === 'downloading' && s !== 'paused';
      if (a === 'resume') return s === 'paused';
      return true;
    });
    if (!items.length) return toast(`None of the selected downloads can be ${label}`);
    if (ask && !confirm(ask.replace('{n}', `${items.length} ${items.length === 1 ? 'download' : 'downloads'}`))) return;
    let ok = 0;
    for (const i of items) {
      if (await api.post(`/activity/${i.acquisition.id}/${a}`).then(() => true).catch(() => false)) ok++;
    }
    toast(`${ok} ${ok === 1 ? 'download' : 'downloads'} ${label}`);
    if (a.startsWith('cancel')) picked = {};
    load();
  }
  async function clearBlocklist() {
    if (!confirm(`Allow all ${blocklist.length} blocklisted releases again?`)) return;
    await act(() => api.post('/blocklist/clear'), 'Blocklist cleared');
    load();
  }

  async function toggleQueue() {
    const r = await act(() => api.post(`/queue/${data.paused ? 'resume' : 'pause'}`));
    if (r) data.paused = r.paused;
  }

  /** What a finished piece of work came to, in a line: sizes, how long it took and with what. */
  function outcome(h: any): string {
    const d = h.data ?? {};
    if (h.kind === 'compact_made') return [`${bytes(d.from_bytes ?? 0)} to ${bytes(d.bytes ?? 0)}`, d.seconds ? `in ${duration(d.seconds)}` : '', d.how === 'hardware' ? 'on the video hardware' : d.how === 'software' ? 'on the processor' : ''].filter(Boolean).join(' · ');
    if (h.kind === 'moved') return [d.bytes ? bytes(d.bytes) : '', d.kept_original ? 'the original stays where it was' : ''].filter(Boolean).join(' · ');
    if (h.kind === 'audiobook_filed') return [d.seconds ? `${Math.round(d.seconds / 360) / 10} h` : '', d.size ? bytes(d.size) : '', d.indexer ?? ''].filter(Boolean).join(' · ');
    if (h.kind === 'album_filed') return [d.size ? bytes(d.size) : '', d.indexer ?? ''].filter(Boolean).join(' · ');
    if (h.kind === 'book_got') return d.florilegium ? 'sent to Florilegium' : d.kept ? 'kept in Spool' : '';
    return '';
  }
  // Downloads that finished and other work that did, together, newest first.
  const finished = $derived(
    [...recent.map((i: any) => ({ at: i.acquisition.updated_at, item: i })), ...(data.done ?? []).map((h: any) => ({ at: h.ts, work: h }))].sort((a, b) => b.at - a.at).slice(0, 30),
  );
</script>

<!-- What a piece of history is about: a title, an album or a book. -->
{#snippet about(h: any)}
  {#if h.title_id}<a href="#/title/{h.title_id}"><b>{h.title ?? 'Removed title'}</b></a>
  {:else if h.data?.want_id}<a href="#/wanted/{h.data.want_id}"><b>{h.data.album}</b></a> <span class="muted">{h.data.artist}</span>
  {:else if h.data?.book_id}<a href="#/book/{h.data.book_id}"><b>{h.data.book}</b></a> <span class="muted">{(h.data.authors ?? []).join(', ')}</span>
  {:else if h.data?.video}<b>{h.data.video}</b>{#if h.data.channel} <span class="muted">{h.data.channel}</span>{/if}{/if}
{/snippet}

<header class="head">
  <h1>Activity</h1>
  {#if tab === 'queue'}
    <div class="row">
      {#if totalSpeed > 0}<span class="muted speed">{bytes(totalSpeed)}/s</span>{/if}
      <button class="btn" title={data.paused ? 'Find, download and file again' : 'Find and fetch nothing by itself, and hold downloads, until set going again'} onclick={toggleQueue}>{data.paused ? 'Resume' : 'Pause'}</button>
    </div>
  {/if}
</header>

<div class="tabs" role="tablist">
  {#each [['queue', 'Queue'], ['history', 'History'], ['deleted', 'Recently deleted'], ['blocklist', 'Blocklist'], ['space', 'Space'], ['upkeep', 'Upkeep']] as [id, label]}
    <a role="tab" aria-selected={tab === id} class:on={tab === id} href="#/activity/{id}" style="white-space:nowrap">{label}</a>
  {/each}
</div>

{#if tab === 'queue'}
  {#if data.paused}<div class="notice">Downloads are paused.</div>{/if}
  {#if totals.count > 0}
    <div class="card summary">
      <div class="row wrap figures">
        <div><b>{bytes(totals.done)}</b> <span class="muted">of {bytes(totals.total)}</span></div>
        <div class="muted">{totals.count} {totals.count === 1 ? 'download' : 'downloads'} left{totals.arrived ? `, ${totals.arrived} finished` : ''}{totals.waiting ? `, ${totals.waiting} paused or waiting` : ''}</div>
        {#if totals.left > 0}<div class="muted">{bytes(totals.left)} to go{totals.eta != null ? ` · about ${duration(totals.eta)} at ${bytes(totalSpeed)}/s` : ''}</div>{/if}
        <span class="grow"></span>
        {#if app.status?.free_bytes != null}<div class="muted" class:low={app.status.free_bytes < totals.left}>{bytes(app.status.free_bytes)} free on {app.status.free_on ?? 'disk'}</div>{/if}
      </div>
      <div class="progress" role="progressbar" aria-label="Queue progress" aria-valuenow={Math.round(pct(totals.done, totals.total))} aria-valuemin="0" aria-valuemax="100"><i style="width:{pct(totals.done, totals.total)}%"></i></div>
    </div>
  {/if}
  {#if (data.playing ?? []).length}
    <div class="section-title movehead">Playing now</div>
    <div class="stack moves">
      {#each data.playing as p (p.title_id + p.since)}
        <div class="card item">
          <div class="grow">
            <div class="row wrap top">
              <a class="t" href="#/title/{p.title_id}">{p.title}</a>
              <span class="chip accent">{p.from ? `From ${p.from}` : 'Through this Spool'}</span>
              {#if p.account}<span class="chip">{p.account}{p.device ? ` on ${p.device}` : ''}</span>{/if}
            </div>
          </div>
        </div>
      {/each}
    </div>
  {/if}
  {#if moving}
    <div class="section-title movehead">Moving to another location</div>
    <div class="stack moves">
      {#if moves.now}
        {@const m = moves.now}
        <div class="card item">
          <div class="grow">
            <div class="row wrap top">
              <a class="t" href="#/title/{m.title_id}">{m.title ?? 'Unknown title'}</a>
              <span class="chip {m.stopping ? 'warn' : 'accent'}">{m.stopping ? 'Stopping' : !m.total ? 'Getting ready' : m.done >= m.total ? 'Finishing' : 'Copying'}</span>
              {#if m.to}<span class="chip">{m.from ? `${m.from} to ${m.to}` : `To ${m.to}`}</span>{/if}
            </div>
            {#if m.total}
              <div class="progress" role="progressbar" aria-label="Move progress" aria-valuenow={Math.round(pct(m.done, m.total))} aria-valuemin="0" aria-valuemax="100"><i style="width:{pct(m.done, m.total)}%"></i></div>
              <div class="faint why">
                {#if m.stopping}Cancelled. Removing what was copied; it stays where it was.
                {:else if m.done >= m.total}Copied. Checking it and taking the original away.
                {:else}{bytes(m.done)} of {bytes(m.total)}{moveSpeed > 0 ? ` · ${bytes(moveSpeed)}/s · about ${duration((m.total - m.done) / moveSpeed)} left` : ''}{/if}
              </div>
            {:else}
              <div class="faint why">Reading what is in its folder.</div>
            {/if}
          </div>
          {#if !m.stopping && !(m.total && m.done >= m.total)}
            <div class="buttons"><button class="btn small ghost danger" onclick={() => stopMove(m)}>Cancel</button></div>
          {/if}
        </div>
      {/if}
      {#if moves.waiting.length}
        <div class="card waiting">
          <div class="row">
            <span class="muted grow">{moves.waiting.length} waiting {moves.waiting.length === 1 ? 'its' : 'their'} turn</span>
            {#if moves.waiting.length > 1}<button class="btn small ghost" onclick={() => cancelMoves()}>Cancel all waiting</button>{/if}
          </div>
          {#each moves.waiting as m (m.title_id)}
            <div class="row">
              <a class="grow truncate" href="#/title/{m.title_id}">{m.title ?? 'Unknown title'}</a>
              <span class="faint dest">{m.from && m.to ? `${m.from} to ${m.to}` : m.to ? `To ${m.to}` : ''}</span>
              <button class="btn small ghost" aria-label="Cancel the move of {m.title ?? 'this title'}" onclick={() => cancelMoves(m.title_id)}>Cancel</button>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  {#if encoding}
    <div class="section-title movehead">Making compact versions</div>
    <div class="stack moves">
      {#each compact.now as c (c.file_id)}
        <div class="card item">
          <div class="grow">
            <div class="row wrap top">
              <a class="t" href="#/title/{c.title_id}">{named(c)}</a>
              <span class="chip {c.stopping ? 'warn' : 'accent'}">{c.stopping ? 'Stopping' : !c.total_ms ? 'Getting ready' : c.done_ms < c.total_ms ? `Encoding on ${c.by || compact.here}` : c.by && c.back ? `Coming back from ${c.by}` : 'Checking'}</span>
              {#if c.kept}<span class="chip" title="The original is kept on {c.kept}, a location on {c.kept_on}">From {c.kept} on {c.kept_on}</span>{/if}
              {#if c.how}<span class="chip" title={c.how === 'hardware' ? `On ${c.by || 'this machine'}'s video hardware` : 'On the processor, which is slower'}>{c.how === 'hardware' ? 'Hardware' : 'Software'}</span>{/if}
            </div>
            {#if c.total_ms}
              <div class="progress" role="progressbar" aria-label="Compact version progress" aria-valuenow={Math.round(pct(c.done_ms, c.total_ms))} aria-valuemin="0" aria-valuemax="100"><i style="width:{pct(c.done_ms, c.total_ms)}%"></i></div>
              <div class="faint why">
                {#if c.stopping}Cancelled. Throwing away what was made; the original is untouched.
                {:else if c.done_ms >= c.total_ms}{c.by ? `Made on ${c.by}. Bringing it back${c.back > 1 ? `: ${bytes(c.back)} so far` : ''}, then checking it before it is given its name.` : 'Made. Reading it back to check it before it is given its name.'}
                {:else}{duration(c.done_ms / 1000)} of {duration(c.total_ms / 1000)} of the film{c.speed > 0 ? ` · ${c.speed.toFixed(1)}× the speed it plays · about ${duration((c.total_ms - c.done_ms) / 1000 / c.speed)} left` : ''}{c.size ? ` · from ${bytes(c.size)}` : ''}{/if}
              </div>
            {:else}
              <div class="faint why">Working out what is in the file.</div>
            {/if}
          </div>
          {#if !c.stopping}<div class="buttons"><button class="btn small ghost danger" onclick={() => cancelCompact(c)}>Cancel</button></div>{/if}
        </div>
      {/each}
      {#if compact.waiting_count}
        <div class="card waiting">
          <div class="row">
            <span class="muted grow">{compact.waiting_count} waiting {compact.held ? 'until Spool has been restarted' : compact.waiting_count === 1 ? 'its turn' : 'their turn'}</span>
            {#if compact.waiting_count > 1}<button class="btn small ghost" onclick={() => cancelCompact()}>Cancel all waiting</button>{/if}
          </div>
          {#each compact.waiting.slice(0, 8) as c (c.file_id)}
            <div class="row">
              <a class="grow truncate" href="#/title/{c.title_id}">{named(c)}</a>
              <span class="faint dest">{c.size ? bytes(c.size) : ''}</span>
              <button class="btn small ghost" aria-label="Cancel the compact version of {named(c)}" onclick={() => cancelCompact(c)}>Cancel</button>
            </div>
          {/each}
          {#if compact.waiting_count > 8}<div class="faint small">and {compact.waiting_count - 8} more</div>{/if}
        </div>
      {/if}
    </div>
  {/if}
  {#if !queue.length && !data.downloads?.length && !data.videos?.length && loaded}
    <div class="card empty">Nothing is downloading.</div>
  {/if}
  {#if queue.length > 1}
    <label class="row pickall"><input class="tick" type="checkbox" checked={allPicked} onchange={pickAll} /> <span class="muted">Select all {queue.length}</span></label>
  {/if}
  <div class="stack">
    {#each queue as i (i.acquisition.id)}
      {@const a = i.acquisition}
      {@const j = live(i)}
      <div class="card item" class:blocked={a.state === 'import_blocked'} class:picked={picked[a.id]}>
        {#if queue.length > 1}<input class="tick" type="checkbox" aria-label="Select {i.title ?? 'download'}" bind:checked={picked[a.id]} />{/if}
        <div class="grow">
          <div class="row wrap top">
            <a class="t" href="#/title/{a.title_id}">{i.title ?? 'Unknown title'}</a>
            <span class="chip {a.state === 'import_blocked' ? 'warn' : 'accent'}">{a.state === 'downloading' ? STATE_LABEL[j?.state ?? 'queued'] : STATE_LABEL[a.state]}</span>
            <span class="chip">{qualityName(a.quality, i.kind)}</span>
            {#if i.on}<span class="chip" title="Downloaded, unpacked and filed by the helper on {i.on}, on its own disks">On {i.on}</span>{/if}
          </div>
          <div class="mono faint break rel">{a.release.title}</div>
          <JobLine job={j} state={a.state} error={a.error} size={a.release.size} />
          <div class="faint why">{a.release.indexer} · {a.reason}</div>
        </div>
        <div class="buttons">
          {#if a.state === 'downloading' && j && j.state !== 'paused'}<button class="btn small" onclick={() => action(a.id, 'pause')}>Pause</button>{/if}
          {#if j?.state === 'paused'}<button class="btn small" onclick={() => action(a.id, 'resume')}>Resume</button>{/if}
          {#if a.state === 'import_blocked'}<button class="btn small" onclick={() => action(a.id, 'import_anyway', 'Importing')}>Import anyway</button>{/if}
          <button class="btn small" onclick={() => action(a.id, 'cancel_blocklist', 'Removed. Looking for another release.')}>Remove and find another</button>
          <button class="btn small ghost danger" onclick={() => action(a.id, 'cancel', 'Removed')}>Remove</button>
        </div>
      </div>
    {/each}
    {#each data.downloads as j (j.id)}
      <div class="card item">
        <div class="grow">
          <!-- A download for an album or an audiobook is named by it, as a title's is; the release goes under it. -->
          <div class="row wrap top">{#if j.for}<a class="t" href={j.for.link}>{j.for.name}</a>{:else}<span class="t">{j.name}</span>{/if}<span class="chip">{j.for ? (j.for.kind === 'album' ? 'Album' : 'Audiobook') : STATE_LABEL[j.state] ?? j.state}</span></div>
          {#if j.for}<div class="mono faint break rel">{j.name}</div>{/if}
          <JobLine job={app.jobs[j.id] ?? j} state="downloading" error={j.error} />
          {#if !j.for}<div class="faint why">Not linked to a title</div>{/if}
        </div>
        <div class="buttons"><button class="btn small ghost danger" onclick={async () => { await act(() => api.del(`/jobs/${j.id}`)); load(); }}>Remove</button></div>
      </div>
    {/each}
    {#each data.videos ?? [] as v (`v${v.id}`)}
      <!-- A video from a site: fetched by yt-dlp, not from Usenet. -->
      <div class="card item">
        <div class="grow">
          <div class="row wrap top"><a class="t" href="#/discover?kind=videos">{v.title}</a><span class="chip">{v.site}</span></div>
          {#if v.channel}<div class="mono faint break rel">{v.channel}</div>{/if}
          <div class="muted small">{v.state === 'queued' ? 'Waiting its turn' : v.state === 'filing' ? 'Filing into the library' : v.progress?.total_bytes ? `${bytes(v.progress.done_bytes)} of ${bytes(v.progress.total_bytes)}` : 'Starting'}</div>
          {#if v.state === 'fetching' && v.progress?.total_bytes}<div class="progress" aria-hidden="true"><i style="width:{pct(v.progress.done_bytes, v.progress.total_bytes)}%"></i></div>{/if}
        </div>
        <div class="buttons"><button class="btn small ghost danger" onclick={async () => { await act(() => api.del(`/videos/${v.id}`)); load(); }}>Remove</button></div>
      </div>
    {/each}
  </div>

  {#if finished.length}
    <div class="section-title" style="margin:28px 0 10px">Recently finished</div>
    <div class="card scroll-x">
      <table class="table">
        <tbody>
          {#each finished as f (f.item ? `a${f.item.acquisition.id}` : `h${f.work.id}`)}
            {#if f.item}
              {@const a = f.item.acquisition}
              <tr>
                <td style="white-space:nowrap"><span class="chip {a.state === 'imported' ? 'ok' : a.state === 'failed' ? 'bad' : ''}">{STATE_LABEL[a.state]}</span></td>
                <td><a href="#/title/{a.title_id}"><b>{f.item.title}</b></a><div class="mono faint break">{a.release.title}</div>{#if a.error}<div class="err">{a.error}</div>{/if}</td>
                <td class="muted" style="white-space:nowrap">{ago(a.updated_at)}</td>
              </tr>
            {:else}
              {@const h = f.work}
              <tr>
                <td style="white-space:nowrap"><span class="chip {h.tone}">{h.label}</span></td>
                <td>{@render about(h)}{#if outcome(h)}<div class="muted small">{outcome(h)}</div>{/if}{#if h.data.reason ?? h.data.error}<div class="err">{h.data.reason ?? h.data.error}</div>{/if}</td>
                <td class="muted" style="white-space:nowrap">{ago(h.ts)}</td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
{:else if tab === 'history'}
  {#if !history.length && loaded}<div class="card empty">No history yet.</div>{:else}
    <div class="card scroll-x">
      <table class="table">
        <tbody>
          {#each history as h (h.id)}
            <tr>
              <td style="white-space:nowrap"><span class="chip {h.tone}">{h.label}</span></td>
              <td>
                {@render about(h)}
                {#if h.data.covers}<span class="muted"> {h.data.covers}</span>{/if}
                <div class="mono faint break">{h.data.release ?? h.data.path ?? h.data.to ?? ''}</div>
                {#if outcome(h)}<div class="muted small">{outcome(h)}</div>{/if}
                {#if h.data.reason ?? h.data.error}<div class="muted small">{h.data.reason ?? h.data.error}</div>{/if}
              </td>
              <td class="muted" style="white-space:nowrap">{ago(h.ts)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
{:else if tab === 'deleted'}
  <Deleted />
{:else if tab === 'space'}
  <div class="panes"><Space /></div>
{:else if tab === 'upkeep'}
  <div class="panes"><Upkeep /></div>
{:else}
  {#if !blocklist.length && loaded}<div class="card empty">No releases are blocklisted.</div>{:else}
    {#if blocklist.length > 1}<div class="row" style="justify-content:flex-end;margin-bottom:10px"><button class="btn small" onclick={clearBlocklist}>Allow all {blocklist.length} again</button></div>{/if}
    <div class="card scroll-x">
      <table class="table">
        <tbody>
          {#each blocklist as b (b.id)}
            <tr>
              <td><a href="#/title/{b.title_id}"><b>{b.title ?? 'Removed title'}</b></a><div class="mono faint break">{b.release_title}</div><div class="muted small">{b.reason}</div></td>
              <td class="muted" style="white-space:nowrap">{ago(b.ts)}</td>
              <td><button class="btn small" onclick={async () => { await act(() => api.del(`/blocklist/${b.id}`), 'Allowed again'); load(); }}>Allow again</button></td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
{/if}

{#if tab === 'queue' && chosen.length}
  <div class="bulkbar" role="toolbar" aria-label="Actions for selected downloads">
    <span class="n">{chosen.length} selected</span>
    <button class="btn small ghost" onclick={() => (picked = {})}>Select none</button>
    <span class="sep"></span>
    <button class="btn small" onclick={() => bulk('pause', 'paused')}>Pause</button>
    <button class="btn small" onclick={() => bulk('resume', 'resumed')}>Resume</button>
    <button class="btn small" onclick={() => bulk('cancel_blocklist', 'removed; looking for other releases', 'Remove {n} and look for other releases?')}>Remove and find another</button>
    <button class="btn small ghost danger" onclick={() => bulk('cancel', 'removed', 'Remove {n}?')}>Remove</button>
  </div>
{/if}

<style>
  .movehead {
    margin: 4px 0 10px;
  }
  .moves {
    margin-bottom: 24px;
  }
  .moves .progress {
    margin: 10px 0 6px;
  }
  .waiting {
    padding: 12px 16px;
    display: grid;
    gap: 6px;
    font-size: 14px;
  }
  .waiting .row {
    gap: 12px;
    align-items: center;
  }
  .waiting .dest {
    white-space: nowrap;
  }
  .pickall {
    gap: 8px;
    margin: 0 0 10px 2px;
    cursor: pointer;
    font-size: 14px;
  }
  .item.picked {
    border-color: var(--accent);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
    margin-bottom: 16px;
  }
  .speed {
    font-variant-numeric: tabular-nums;
  }
  .tabs {
    display: flex;
    gap: 22px;
    border-bottom: 1px solid var(--line);
    margin-bottom: 20px;
  }
  .tabs a {
    padding: 9px 0;
    color: var(--muted);
    font-weight: 550;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
  }
  .tabs a.on {
    color: var(--text);
    border-color: var(--accent);
  }
  .notice {
    padding: 10px 14px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--warn) 15%, transparent);
    margin-bottom: 14px;
    font-size: 14px;
  }
  .summary {
    padding: 14px 16px;
    margin-bottom: 14px;
    display: grid;
    gap: 10px;
  }
  .figures {
    gap: 8px 22px;
    font-variant-numeric: tabular-nums;
  }
  .figures b {
    font-size: 17px;
  }
  .low {
    color: var(--warn);
  }
  .item {
    display: flex;
    gap: 16px;
    padding: 15px;
    align-items: flex-start;
  }
  .item.blocked {
    border-color: color-mix(in srgb, var(--warn) 45%, var(--line));
  }
  .top {
    margin-bottom: 3px;
  }
  /* Release names run long and have no spaces to break at: they wrap anywhere rather than
     push the card, and the page, past the screen's edge. */
  .item .grow {
    flex: 1;
    min-width: 0;
  }
  .t {
    font-weight: 650;
    font-size: 15.5px;
    overflow-wrap: anywhere;
    min-width: 0;
  }
  .rel {
    margin-bottom: 8px;
    overflow-wrap: anywhere;
  }
  .why {
    font-size: 12.5px;
    margin-top: 7px;
  }
  .buttons {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: stretch;
  }
  .err {
    color: var(--bad);
    font-size: 13px;
    margin-top: 3px;
  }
  .small {
    font-size: 13px;
  }
  @media (max-width: 760px) {
    .item {
      flex-direction: column;
    }
    .buttons {
      flex-direction: row;
      flex-wrap: wrap;
    }
  }
</style>
