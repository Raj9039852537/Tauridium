<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { getServiceTabs, serviceTab, type BrowserTab, type BrowserTabs } from "../lib/browser";

  /** Reveals the service's active tab, creating its page if needed. */
  let { serviceId, serviceName, onshow, extraActive = $bindable(false) }:
    { serviceId: string; serviceName: string; onshow: () => Promise<void>; extraActive?: boolean } = $props();

  let tabs = $state<BrowserTabs>({ tabs: [], active: 0 });
  let failure = $state("");

  async function attempt(action: () => Promise<void>) {
    failure = "";
    try { await action(); } catch (error) { failure = String(error); }
  }

  async function refresh(id: string) {
    const next = await getServiceTabs(id);
    // Ignore an answer for a service switched away from.
    if (id === serviceId) tabs = next;
  }

  function change(action: "select" | "close" | "reopen" | "next" | "previous", key: number | null = null) {
    return attempt(async () => {
      tabs = await serviceTab(serviceId, action, key);
      await onshow();
    });
  }

  const name = (tab: BrowserTab) => (tab.key === 0 ? serviceName : tab.title || tab.url);

  function windowKeys(event: KeyboardEvent) {
    if (tabs.tabs.length < 2 || !event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const action = ({ w: "close", pageup: "previous", pagedown: "next" } as const)[event.key.toLowerCase() as "w" | "pageup" | "pagedown"];
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    void change(action);
  }

  $effect(() => { extraActive = tabs.active !== 0; });

  $effect(() => {
    const id = serviceId;
    tabs = { tabs: [], active: 0 };
    void attempt(() => refresh(id));
  });

  onMount(() => {
    const stops: (() => void)[] = [];
    let gone = false;
    const on = (event: string, run: (payload: string) => void) =>
      void listen<string>(event, (message) => run(message.payload)).then((stop) => {
        if (gone) stop();
        else stops.push(stop);
      });
    on("service-tabs-opened", (id) => {
      if (id === serviceId) void attempt(async () => { await refresh(id); await onshow(); });
    });
    on("service-tabs-updated", (id) => {
      if (id === serviceId) void attempt(() => refresh(id));
    });
    on("browser-shortcut", (action) => void change(action as "close" | "previous" | "next"));
    return () => {
      extraActive = false;
      gone = true;
      for (const stop of stops) stop();
    };
  });
</script>

<svelte:window onkeydowncapture={windowKeys} />

{#if tabs.tabs.length > 1}
  <div class="strip" role="tablist" aria-label={`Tabs of ${serviceName}`}>
    {#each tabs.tabs as tab (tab.key)}
      <div class="service-tab" class:active={tab.key === tabs.active}>
        <button type="button" role="tab" class="name" aria-selected={tab.key === tabs.active}
          title={tab.key === 0 ? serviceName : `${name(tab)}\n${tab.url}`}
          onclick={() => change("select", tab.key)}
          onauxclick={(event) => { if (event.button === 1 && tab.key !== 0) void change("close", tab.key); }}>{name(tab)}</button>
        {#if tab.key !== 0}
          <button type="button" class="close" aria-label={`Close ${name(tab)}`} title="Close tab (Ctrl+W)"
            onclick={() => change("close", tab.key)}>×</button>
        {/if}
      </div>
    {/each}
    {#if failure}<span role="alert" title={failure}>{failure}</span>{/if}
  </div>
{/if}

<style>
  button { font-family: inherit; border: 0; background: transparent; color: var(--text2); cursor: pointer; }
  .strip { position: absolute; top: 0; left: 0; right: 0; z-index: 1; box-sizing: border-box; height: 34px; display: flex; align-items: flex-end; gap: 2px; padding: 4px 8px 0; min-width: 0; border-bottom: 1px solid var(--border); }
  .service-tab { flex: 0 1 180px; min-width: 0; height: 29px; display: flex; align-items: center; border: 1px solid transparent; border-bottom: 0; border-radius: 8px 8px 0 0; }
  .service-tab.active { border-color: var(--border); background: var(--hover); }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: left; padding: 0 4px 0 10px; font-size: 12px; }
  .close { flex: none; width: 22px; height: 22px; padding: 0; border-radius: 6px; }
  .close:hover { background: var(--hover); }
  [role="alert"] { align-self: center; max-width: 35%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--danger, #d9534f); font-size: 12px; }
</style>
