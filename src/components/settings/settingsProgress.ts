/** Short inspections should not flash a spinner. Once visible, keep it in
 * place until the user has had a chance to perceive the operation. */
export async function withProgress<T>(run: () => Promise<T>, show: () => void): Promise<T> {
  let hideAfter = 0;
  const timer = window.setTimeout(() => {
    hideAfter = Date.now() + 300;
    show();
  }, 150);
  try {
    return await run();
  } finally {
    window.clearTimeout(timer);
    const remaining = hideAfter - Date.now();
    if (remaining > 0) await new Promise(resolve => window.setTimeout(resolve, remaining));
  }
}
