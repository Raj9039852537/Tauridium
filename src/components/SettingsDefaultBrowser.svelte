<script lang="ts">
  import { onMount } from "svelte";
  import {
    defaultBrowserStatus, registerDefaultBrowser, unregisterDefaultBrowser, type DefaultBrowserStatus,
  } from "../lib/browser";
  import "./settingsPanel.css";

  let status = $state<DefaultBrowserStatus | null>(null);
  let failure = $state("");

  async function run(action: () => Promise<DefaultBrowserStatus>) {
    failure = "";
    try { status = await action(); } catch (error) { failure = String(error); }
  }

  onMount(() => { void run(defaultBrowserStatus); });
</script>

{#if status?.supported}
  <section class="blocking" aria-label="Default browser">
    <h3>Default browser</h3>
    <p>Links from other apps open in a new Browser tab. Windows makes you pick the default yourself: the button registers Tauridium and opens that page, where you select Tauridium for HTTP and HTTPS. If you move the program folder, register again.</p>
    <div>
      <button type="button" onclick={() => run(registerDefaultBrowser)}>
        {status.registered ? "Open Windows default apps" : "Register and open Windows settings"}
      </button>
      {#if status.registered}
        <button type="button" onclick={() => run(unregisterDefaultBrowser)}>Remove registration</button>
      {/if}
    </div>
    {#if failure}<p class="failure" role="alert">{failure}</p>{/if}
  </section>
{/if}

<style>
  button { font-family: inherit; }
</style>
