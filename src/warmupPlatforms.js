export function targetApp() {
  const configured = import.meta.env.VITE_TARGET_APP || 'all'
  try {
    return JSON.parse(localStorage.getItem('whitelabel_config'))?.targetApp || configured
  } catch {
    return configured
  }
}
