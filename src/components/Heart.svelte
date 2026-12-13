<script lang="ts">
  import idle from '../assets/heart.svg';
  import active from '../assets/heart-recording.svg';

  let { recording, size }: { recording: boolean; size: number } = $props();
</script>

<img src={recording ? active : idle} alt="x-talk" width={size} height={size} />
