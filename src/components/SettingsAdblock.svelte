<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getAdblock, getHiddenElements, importFilterList, restoreHiddenElement, setAdblock, updateFilterLists, type AdblockConfig, type AdblockStatus, type HiddenElement } from "../lib/blocking";
  import "./settingsPanel.css";

  let { services, pickElement }: {
    services: { id: string; name: string }[];
    pickElement: (serviceId: string) => void;
  } = $props();
  let hidden = $state<HiddenElement[]>([]);

  const LISTS = [
    ["builtin", "Built-in (from Sift)", "Common ad and tracker domains, YouTube and SoundCloud rules."],
    ["easylist", "EasyList", "Large community ad list. Downloaded from easylist.to."],
    ["easyprivacy", "EasyPrivacy", "Large community tracker list. Downloaded from easylist.to."],
    ["ublock-filters", "uBlock filters", "Downloaded from ublockorigin.github.io."],
    ["ublock-privacy", "uBlock privacy", "Downloaded from ublockorigin.github.io."],
    ["ublock-badware", "uBlock badware risks", "Downloaded from ublockorigin.github.io."],
    ["adguard-base", "AdGuard Base", "Downloaded from filters.adtidy.org."],
    ["fanboy-annoyance", "Fanboy Annoyances", "Downloaded from secure.fanboy.co.za."],
  ] as const;

  let status = $state<AdblockStatus | null>(null);
  let urls = $state("");
  let rules = $state("");
  let busy = $state(false);
  let failure = $state("");

  function adopt(next: AdblockStatus) {
    status = next;
    urls = next.config.customListUrls.join("\n");
    rules = next.config.customRules;
  }

  async function run(action: () => Promise<AdblockStatus>) {
    busy = true;
    failure = "";
    try {
      adopt(await action());
    } catch (error) {
      failure = String(error);
    } finally {
      busy = false;
    }
  }

  function save(change: Partial<AdblockConfig>) {
    if (!status) return;
    const config = { ...$state.snapshot(status.config), ...change };
    void run(() => setAdblock(config));
  }

  function toggle(list: string[], value: string, on: boolean) {
    return on ? [...list, value] : list.filter((entry) => entry !== value);
  }

  async function importList() {
    const path = await open({ multiple: false, directory: false, filters: [{ name: "Filter list", extensions: ["txt"] }] });
    if (typeof path === "string") await run(() => importFilterList(path));
  }

  async function restore(item: HiddenElement) {
    try { hidden = await restoreHiddenElement(item.host, item.selector); }
    catch (error) { failure = String(error); }
  }

  onMount(() => {
    void run(getAdblock);
    getHiddenElements().then((items) => { hidden = items; }, (error) => { failure = String(error); });
  });
</script>

<section class="blocking" aria-busy={busy} aria-label="Ad blocking">
  {#if failure}<p class="failure" role="alert">{failure}</p>{/if}
  {#if status}
    {#if !status.supported}
      <p>Ad blocking currently works on Windows only. Choices made here have no effect on this system.</p>
    {/if}
    <label class="card">
      <span class="grow">Block ads and trackers in services</span>
      <input type="checkbox" checked={status.config.enabled} disabled={busy}
        onchange={(event) => save({ enabled: event.currentTarget.checked })} />
    </label>
    <p role="status">
      {busy ? "Working…" : `${status.ruleCount} rules loaded. ${status.blockedThisSession} requests blocked since start.`}
      Network changes apply to the next request; reload a service to refresh hidden elements.
    </p>
    {#each status.problems as problem (problem)}<p class="failure">{problem}</p>{/each}
    {#if status.missingLists.length}
      <p class="failure">Not downloaded yet: {status.missingLists.join(", ")}</p>
    {/if}

    <h3>Filter lists</h3>
    {#each LISTS as [id, label, description] (id)}
      <label class="card">
        <span class="grow">{label}<br /><small>{description}</small></span>
        <input type="checkbox" checked={status.config.lists.includes(id)} disabled={busy}
          onchange={(event) => save({ lists: toggle(status!.config.lists, id, event.currentTarget.checked) })} />
      </label>
    {/each}
    <p>Additional lists, one https address per line.</p>
    <textarea rows="3" aria-label="Additional filter list addresses" bind:value={urls}></textarea>
    <p>Your own rules (for example <code>||ads.example.com^</code> or <code>example.com##.banner</code>).</p>
    <textarea rows="5" aria-label="Custom filter rules" bind:value={rules}></textarea>
    <div>
      <button type="button" disabled={busy}
        onclick={() => save({ customListUrls: urls.split("\n"), customRules: rules })}>Save lists and rules</button>
      <button type="button" disabled={busy} onclick={() => run(updateFilterLists)}>Update downloaded lists</button>
      <button type="button" disabled={busy} onclick={importList}>Import list file…</button>
    </div>
    {#each status.config.localLists as list (list.id)}
      <div class="card">
        <span class="grow">{list.name}</span>
        <button type="button" disabled={busy}
          onclick={() => save({ localLists: status!.config.localLists.filter((entry) => entry.id !== list.id) })}>Remove</button>
      </div>
    {/each}

    <h3>Hidden elements</h3>
    <p>Pick parts of a page to hide them permanently on that site.</p>
    <div>
      {#each services as service (service.id)}
        <button type="button" disabled={!status.supported} onclick={() => pickElement(service.id)}>Pick in {service.name}</button>
      {/each}
    </div>
    {#each hidden as item (item.host + item.selector)}
      <div class="card">
        <span class="grow">{item.label || item.selector}<br /><small>{item.host}</small></span>
        <button type="button" onclick={() => restore(item)}>Restore</button>
      </div>
    {/each}

    <h3>Services</h3>
    <p>Turn blocking off for a service that misbehaves.</p>
    {#each services as service (service.id)}
      <label class="card">
        <span class="grow">{service.name}</span>
        <input type="checkbox" checked={!status.config.disabledServices.includes(service.id)} disabled={busy}
          onchange={(event) => save({ disabledServices: toggle(status!.config.disabledServices, service.id, !event.currentTarget.checked) })} />
      </label>
    {/each}
  {/if}
</section>

<style>
  input, textarea, button { font-family: inherit; }
</style>
