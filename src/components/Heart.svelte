<script lang="ts">
  import idle from '../assets/heart.svg';
  import active from '../assets/heart-recording.svg';

  let { recording, size }: { recording: boolean; size: number } = $props();
</script>

<img src={recording ? active : idle} alt="" width={size} height={size} />
