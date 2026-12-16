<script lang="ts">
  /**
   * The Praxis Desk brand mark, rendered with crisp multi-resolution PNG tiers.
   */
  let { size = 20, class: klass = '' }: { size?: number; class?: string } = $props();

  const src = $derived(
    size <= 32
      ? '/images/praxis-logo-64.png'
      : size <= 64
        ? '/images/praxis-logo-128.png'
        : size <= 128
          ? '/images/praxis-logo-256.png'
          : '/images/praxis-logo-512.png',
  );
  const srcset = $derived(
    size <= 32
      ? '/images/praxis-logo-64.png 2x, /images/praxis-logo-128.png 4x'
      : size <= 64
        ? '/images/praxis-logo-128.png 2x, /images/praxis-logo-256.png 4x'
        : '/images/praxis-logo-256.png 2x, /images/praxis-logo-512.png 4x',
  );
</script>

<img
  class="logo {klass}"
  {src}
  {srcset}
  width={size}
  height={size}
  alt=""
  draggable="false"
  aria-hidden="true"
  style="border-radius: 22%; object-fit: cover; display: block; flex: none;"
/>
