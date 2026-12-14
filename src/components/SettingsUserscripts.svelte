<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";
  import {
    getUserscripts, importUserscript, removeUserscript, saveUserscript, setUserscriptEnabled,
    type UserscriptListing,
  } from "../lib/blocking";
  import "./settingsPanel.css";

  let listing = $state<UserscriptListing | null>(null);
  // null: editor closed. An id of null is a new script.
  let editing = $state<{ id: string | null; source: string } | null>(null);
  let busy = $state(false);
  let failure = $state("");
  let notice = $state("");

  async function run(action: () => Promise<UserscriptListing>, done = "") {
    busy = true;
    failure = "";
    notice = "";
    try {
      listing = await action();
      notice = done;
      return true;
    } catch (error) {
      failure = String(error);
      return false;
    } finally {
      busy = false;
    }
  }

  const changed = "Saved. Reload open services.";

  async function chooseFile() {
    const path = await open({
      multiple: false, title: "Userscript file",
      filters: [{ name: "Userscript", extensions: ["js", "txt"] }],
    });
    if (typeof path === "string") await run(() => importUserscript(path), changed);
  }

  async function save() {
    if (!editing) return;
    const { id, source } = editing;
    if (await run(() => saveUserscript(id, source), changed)) editing = null;
  }

  onMount(() => { void run(getUserscripts); });
</script>

<section class="blocking" aria-busy={busy} aria-label="Userscripts">
  <h3>Userscripts</h3>
  {#if listing && !listing.supported}
    <p>Userscripts work on Windows only.</p>
  {:else}
    <p>Tauridium runs these itself, so Violentmonkey is not needed. A script runs in every service whose address matches its @match lines.</p>
    <div>
      <button type="button" disabled={busy} onclick={() => (editing = { id: null, source: "" })}>New script</button>
      <button type="button" disabled={busy} onclick={chooseFile}>Import file…</button>
    </div>
  {/if}
  {#if editing}
    <textarea rows="14" spellcheck="false" aria-label="Userscript source" placeholder="Paste the whole script, header included" bind:value={editing.source}></textarea>
    <div>
      <button type="button" disabled={busy || !editing.source.trim()} onclick={save}>Save script</button>
      <button type="button" disabled={busy} onclick={() => (editing = null)}>Cancel</button>
    </div>
  {/if}
  {#if notice}<p role="status">{notice}</p>{/if}
  {#if failure}<p class="failure" role="alert">{failure}</p>{/if}

  {#each listing?.items ?? [] as item (item.id)}
    <div class="card">
      <span class="grow">{item.name} <small>{item.version}</small></span>
      <label>
        <input type="checkbox" checked={item.enabled} disabled={busy}
          onchange={(event) => { const on = event.currentTarget.checked; void run(() => setUserscriptEnabled(item.id, on), changed); }} />
        Enabled
      </label>
      <button type="button" disabled={busy} onclick={() => (editing = { id: item.id, source: item.source })}>Edit</button>
      <button type="button" disabled={busy} onclick={() => run(() => removeUserscript(item.id), changed)}>Remove</button>
      {#each item.warnings as warning}<p class="failure grow">{warning}</p>{/each}
    </div>
  {/each}
</section>

<style>
  button, textarea { font-family: inherit; }
  textarea { font-family: monospace; }
</style>
