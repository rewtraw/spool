<script lang="ts">
  // The modules this Spool was built with, a card for each: what it does, its settings as it
  // describes them, and how it stands. A Spool with none shows nothing.
  import { api } from '../../lib/api';
  import { conf, saveSettings } from '../../lib/settings.svelte';
  import Secret from '../../components/Secret.svelte';
  import Standing from '../../components/Standing.svelte';

  let modules = $state<any[]>([]);
  let typed = $state<Record<string, string>>({});
  let cleared = $state<Record<string, boolean>>({});
  async function load() {
    const all = await api.get<any[]>('/modules').catch(() => modules);
    for (const m of all) for (const f of m.fields) if (f.secret) (typed[`${m.id}.${f.key}`] ??= ''), (cleared[`${m.id}.${f.key}`] ??= false);
    modules = all;
  }
  load();
  $effect(() => {
    const t = setInterval(load, 10000);
    return () => clearInterval(t);
  });
  async function save(m: any) {
    const change: Record<string, unknown> = {};
    for (const f of m.fields) {
      const at = `${m.id}.${f.key}`;
      const v = conf.g.modules[m.id][f.key];
      change[f.key] = f.secret ? (cleared[at] ? null : typed[at] || undefined) : typeof f.default === 'number' ? Number(v) || f.default : String(v).trim();
    }
    if (!(await saveSettings({ modules: { [m.id]: change } }))) return;
    for (const f of m.fields) if (f.secret) (typed[`${m.id}.${f.key}`] = ''), (cleared[`${m.id}.${f.key}`] = false);
    setTimeout(load, 2000);
  }
</script>

{#each modules as m (m.id)}
  {#if conf.g?.modules?.[m.id]}
    <form onsubmit={(e) => { e.preventDefault(); save(m); }}>
      <fieldset class="card">
        <legend>{m.name}</legend>
        {#if m.about}<p class="muted">{m.about}</p>{/if}
        {#each m.fields as f (f.key)}
          {@const at = `${m.id}.${f.key}`}
          {#if f.secret}
            <Secret label={f.label} set={!!conf.g.secrets?.[`modules.${at}`]} bind:value={typed[at]} bind:cleared={cleared[at]} hint={f.hint} />
          {:else}
            <label class="field" class:narrow={typeof f.default === 'number'}>{f.label}<input class="input" type={typeof f.default === 'number' ? 'number' : 'text'} bind:value={conf.g.modules[m.id][f.key]} autocomplete="off" />{#if f.hint}<span class="hint">{f.hint}</span>{/if}</label>
          {/if}
        {/each}
        <Standing {m} />
        {#if m.fields.length}<div><button class="btn primary">Save</button></div>{/if}
      </fieldset>
    </form>
  {/if}
{/each}
