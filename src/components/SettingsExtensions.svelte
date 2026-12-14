<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";
  import {
    getExtensions, installExtensionFromFolder, installExtensionFromStore, openExtensionPage,
    removeExtension, setExtensionEnabled, type ExtensionItem, type ExtensionListing,
  } from "../lib/blocking";
  import "./settingsPanel.css";

  let { serviceId }: { serviceId: string | null } = $props();

  let listing = $state<ExtensionListing | null>(null);
  let input = $state("");
  let busy = $state(false);
  let failure = $state("");
  let notice = $state("");

  async function run(action: () => Promise<ExtensionListing>, done = "") {
    busy = true;
    failure = "";
    notice = "";
    try {
      listing = await action();
      notice = done;
    } catch (error) {
      failure = String(error);
    } finally {
      busy = false;
    }
  }

  async function chooseFolder() {
    const path = await open({ directory: true, multiple: false, title: "Unpacked extension folder" });
    if (typeof path === "string") await run(() => installExtensionFromFolder(path), "Installed. Reload open services.");
  }

  async function show(item: ExtensionItem, popup: boolean) {
    failure = "";
    if (!serviceId) {
      failure = "Open a service first, then return here.";
      return;
    }
    try {
      await openExtensionPage(item.id, popup, serviceId);
    } catch (error) {
      failure = String(error);
    }
  }

  onMount(() => { void run(getExtensions); });
</script>

<section class="blocking" aria-busy={busy} aria-label="Extensions">
  {#if listing && !listing.supported}
    <p>Extensions work on Windows only.</p>
  {:else}
    <p>Extensions run inside every service. Each service keeps its own extension data, unless services share a sandbox. Reload a service after a change.</p>
    <input type="text" aria-label="Chrome Web Store link or extension ID" placeholder="Chrome Web Store link or extension ID" bind:value={input} />
    <div>
      <button type="button" disabled={busy || !input.trim()}
        onclick={() => run(() => installExtensionFromStore(input), "Installed. Reload open services.")}>Install</button>
      <button type="button" disabled={busy} onclick={chooseFolder}>Load unpacked folder…</button>
      <button type="button" disabled={busy} onclick={() => run(getExtensions)}>Refresh status</button>
    </div>
  {/if}
  {#if busy}<p role="status">Working…</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}
  {#if failure}<p class="failure" role="alert">{failure}</p>{/if}

  {#if listing}
    {#if !listing.items.length}<p>No extensions installed.</p>{/if}
    {#each listing.items as item (item.id)}
      <div class="card">
        <span class="grow">{item.name} <small>{item.version}</small></span>
        <label>
          <input type="checkbox" checked={item.enabled} disabled={busy}
            onchange={(event) => { const on = event.currentTarget.checked; void run(() => setExtensionEnabled(item.id, on)); }} />
          Enabled
        </label>
        {#if item.hasOptions}
          <button type="button" disabled={busy || !item.enabled} onclick={() => show(item, false)}>Options</button>
        {/if}
        {#if item.hasPopup}
          <button type="button" disabled={busy || !item.enabled} onclick={() => show(item, true)}>Popup page</button>
        {/if}
        <button type="button" disabled={busy} onclick={() => run(() => removeExtension(item.id))}>Remove</button>
        {#if item.error}<p class="failure grow">{item.error}</p>{/if}
      </div>
    {/each}
  {/if}
</section>

<style>
  input, button { font-family: inherit; }
</style>
