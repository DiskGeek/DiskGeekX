(() => {
  const button = document.getElementById('copy-task');
  const task = document.getElementById('prompt');
  const status = document.getElementById('copy-status');
  button.hidden = false;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(task.textContent);
      status.textContent = 'Copied';
      document.dispatchEvent(new Event('dgx-copy'));
    } catch {
      const range = document.createRange();
      range.selectNodeContents(task);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      status.textContent = 'Task selected. Use Copy on your device.';
    }
  });
})();
