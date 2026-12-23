<script lang="ts">
  import { api } from '../../lib/api';
  import { act, app, restore } from '../../lib/state.svelte';
  import { ago, bytes } from '../../lib/format';

  let rows = $state<any[] | null>(null);
  let busy = $state(0);
  async function load() {
    rows = (await act(() => api.get<any[]>('/recycled'))) ?? rows ?? [];
  }
  $effect(() => {
    app.tick;
    load();
  });
  async function putBack(r: any) {
    if (r.why === 'replaced' && !confirm(`Put the earlier file of ${r.names[0]} back?\n\nThe one that replaced it goes to the recycle folder. Spool may find a better one again, unless you protect the title.`)) return;
    busy = r.batch;
    await restore(r.batch);
    busy = 0;
    load();
  }
  const WHY: Record<string, string> = { deleted: 'Deleted', replaced: 'Replaced', removed: 'Removed' };
  const left = (until: number) => {
    const days = Math.ceil((until - Date.now() / 1000) / 86400);
    return days <= 0 ? 'goes tonight' : days === 1 ? '1 day left' : `${days} days left`;
  };
</script>

<p class="muted" style="margin:0 0 14px">What was deleted, removed or replaced by a better file waits here for a week. Putting it back returns the files to where they were.</p>
{#if rows && !rows.length}
  <div class="card empty">Nothing has been deleted in the last week.</div>
{:else if rows}
  <div class="card scroll-x">
    <table class="table">
      <tbody>
        {#each rows as r (r.batch)}
          <tr>
            <td>
              <b class="break">{r.names.join(', ')}{r.more ? ` and ${r.more} more` : ''}</b>
              <div class="muted small">{WHY[r.why] ?? r.why} {ago(r.at)} · {r.files ? `${r.files} ${r.files === 1 ? 'file' : 'files'}, ${bytes(r.bytes)}` : 'its files were left where they are'} · {left(r.until)}</div>
              {#if r.away}<div class="muted small">Its files cannot be seen now. Is their disk connected?</div>{/if}
            </td>
            <td style="text-align:right"><button class="btn small" disabled={r.away || !!busy} onclick={() => putBack(r)}>{busy === r.batch ? 'Putting back…' : 'Put back'}</button></td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}
