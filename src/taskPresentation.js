const failurePatterns = [
    ["appClosed", /\bapp_not_on_screen\b/i],
    [
      "switchAccountUsername",
      /\bswitch account failed - username\b[^\r\n]*\bnot found in account switcher\b/i,
    ],
    [
      "switchAccount",
      /\bclick username\b[^\r\n]*\bnot found in account switcher\b/i,
    ],
    ["appUnavailable", /\bapp not installed or version unavailable\b/i],
    [
      "materialAllocation",
      /\bfailed to allocate material files\b|\bno available (?:video|image) files found\b/i,
    ],
    ["proxyCooldown", /\bproxy rotation cooldown active\b/i],
    ["crash", /\bcrashed\[exit=|\bpanicked at\b/i],
    [
      "appLanguage",
      /\b(?:instagram|tiktok) home page language is not supported:\s*best match\b|\b(?:instagram|tiktok)_language_check\b.*\blanguage is not supported\b/i,
    ],
    [
      "device",
      /\bdevice\b.{0,80}\b(?:offline|not found|unauthorized|disconnected)\b|\bno devices?\/emulators? found\b|设备(?:离线|未连接|未授权|不存在)/i,
    ],
    [
      "restricted",
      /\baccount (?:suspended|banned|disabled)\b|账号(?:被封|封禁|停用)/i,
    ],
    [
      "challenge",
      /\bchallenge required\b|\bcheckpoint required\b|需要(?:安全验证|验证码|人机验证)/i,
    ],
    ["login", /\bnot login\b|\b(?:account )?not logged in\b|账号未登录/i],
    [
      "switchAccount",
      /\bswitch account\b.*(?:failed|not found|not match)|\busername not found in account switcher\b|\[switch_account\].*\b(?:getText|click profile) failed\b|\bnot find username\b|切换账号失败/i,
    ],
    [
      "rateLimit",
      /maximum number of attempts reached|\btoo many requests\b|\brate limit(?:ed| exceeded)\b|操作过于频繁/i,
    ],
    [
      "material",
      /\bget_material failed\b|\bfailed to push (?:material|comment image) to device\b|\b(?:no|empty|missing) materials?\b|素材(?:不足|为空|不存在|推送失败)/i,
    ],
    [
      "file",
      /\bno such file or directory\b|\bfailed to (?:read|open|write|flush) (?:existing )?(?:file|data|header)\b|\bno space left on device\b/i,
    ],
    ["appStart", /\bfailed to start (?:tiktok|instagram)\b|应用启动失败/i],
    [
      "automation",
      /\bagent_unavailable\b|\b(?:dumpWindowHierarchy|getUiObject|device_info) (?:failed|returned null)\b|failed to (?:get|dump) UI hierarchy|xpath dump failed|failed to get current activity/i,
    ],
    [
      "settings",
      /\b(?:cannot be empty|is required|keyword required|no valid comment URLs found|invalid post way)\b|参数(?:缺失|无效)/i,
    ],
    [
      "ui",
      /\bwaitForExists (?:not exists|failed)\b|\bunknown page\b|\bhome page not found\b|\b(?:button|tab|field|menu|option|element|EditText|Gallery)\b.*\bnot found\b|\b(?:could not|failed to) find\b.*\b(?:button|option|menu)\b|\b(?:click|click_until|click_offset|click_search)\b.*\bfailed\b|\bwait for\b.*\btimeout\b|找不到(?:控件|按钮)|未知页面/i,
    ],
    ["timeout", /\btimeout\b|\btimed out\b|操作超时/i],
    [
      "connection",
      /\bconnection (?:refused|reset|closed)\b|\berror sending request\b|\bdns error\b|连接(?:被拒绝|重置)/i,
    ],
  ];
export function classifyFailure(e) {
  var r;
  if (typeof e != "string" || !e.trim()) return "unknown";
  const t = e.split(/\s+->\s+/)[0].trim(),
    s = t.replace(
      /^crashed\[exit=[^\]]+\]:\s*Script failed:\s*CustomError\(/i,
      "",
    );
  return (
    ((r = failurePatterns.find(([, i]) => i.test(s))) == null ? void 0 : r[0]) ||
    (s !== t ? "crash" : "unknown")
  );
}

const messages = {
  "intro": "An initial explanation based on this task’s failure message. Check the device and log to confirm the cause.",
  "original": "Original failure message",
  "meaning": "What this means",
  "action": "What to do",
  "general": "More checks",
  "appLanguage": {
    "title": "The app interface language is not supported",
    "meaning": "Automation recognizes buttons and pages using supported interface languages. “Best match en with 1/3 keywords” means the home page matched only 1 of the 3 English labels required for reliable detection, so the task stopped to avoid tapping the wrong controls. It does not mean your caption or account language must be English.",
    "action": "In Instagram, open Profile → menu → Settings and activity → Language, then select English, Simplified Chinese, Russian, or Indonesian. Return to the Instagram home page and confirm its tabs use that language before retrying. Menu names may vary slightly by Instagram version."
  },
  "appClosed": {
    "title": "The app closed during the task",
    "meaning": "When the task ended in error, the selected application was no longer on the screen: the phone was showing the main screen or another application, most likely the application crashed or was closed by the system — on older phones often due to lack of memory — so the next step did not find its button. The task log indicates what the phone was showing.",
    "action": "Open the app on this phone and make sure it's stable. Close the other apps, restart the phone if it hasn't rebooted in a while, and update the app if it keeps crashing. If the system window has been opened instead, answer it once manually. Then repeat the task."
  },
  "appUnavailable": {
    "title": "Cannot read the selected application or version",
    "meaning": "ADB did not confirm the selected package and version, the application may be missing, the wrong clone is selected, or the device's request ended in an error.",
    "action": "Check that the phone is plugged in and unlocked. Open the app or clone manually and check the task. Reconnect the phone as you repeat it and send the full ADB error text."
  },
  "materialAllocation": {
    "title": "Unable to assign available materials",
    "meaning": "The folder may not have the appropriate files, all files have already been used, or the account folder does not match.",
    "action": "Check the folder, file type and account name. If everything is used, add new files. Reset usage marks only consciously so you don't get duplicates."
  },
  "proxyCooldown": {
    "title": "Proxy rotation is still on hold",
    "meaning": "A proxy change is requested before the end of the predetermined waiting interval, which does not necessarily mean that the proxy is malfunctioning.",
    "action": "Wait for the time specified. Check the rotation settings and task intervals, do not re-start the shift during the pause."
  },
  "crash": {
    "title": "The task process exited unexpectedly",
    "meaning": "The script ended before it could report a normal result. The exit code alone does not identify the cause; a program error or resource problem is possible.",
    "action": "Keep the log and exit code. Check whether the task already performed any actions. If this repeats, include the task ID, log and app version in a support ticket."
  },
  "device": {
    "title": "The phone was unavailable",
    "meaning": "The computer could not access the phone needed for this task. It may have disconnected, gone offline, or be waiting for USB debugging authorization.",
    "action": "Check the cable or wireless connection, unlock the phone and accept any USB debugging prompt. Confirm it is online and its screen opens before retrying."
  },
  "restricted": {
    "title": "An account restriction was detected",
    "meaning": "The app showed an account suspension or restriction screen. Retrying the task will not resolve the account state.",
    "action": "Open the account manually and follow the platform’s review or appeal instructions. Resume tasks only after the account can perform the intended action."
  },
  "challenge": {
    "title": "The account needs manual verification",
    "meaning": "The platform requested a security check that interrupted automation. This message alone does not mean the account is banned.",
    "action": "Open the app on the phone and complete the requested verification. Confirm you can access the account normally before retrying."
  },
  "login": {
    "title": "The task could not confirm a logged-in account",
    "meaning": "The script did not reach a usable logged-in session. The account may be signed out or the app may still be on a login screen.",
    "action": "Open the app selected for this task and sign in to the intended account. Complete any prompts and check that its profile page opens before retrying."
  },
  "switchAccountUsername": {
    "title": "Username not found in TikTok account switch",
    "meaning": "TikTok can display a pseudonym or default name like user123456 instead of the saved name, but the account can remain authorized.",
    "action": "Check your account manually in the TikTok switch on your phone. In the account section, open “Additional User Names” for the desired TikTok and add a display name without @. Save the primary name and try again. Add only the names belonging to that account. If it is not logged in to that phone or clone, log in first and update the account mapping."
  },
  "switchAccount": {
    "title": "I was unable to switch to the right account",
    "meaning": "No account switch or target account was found, or the username did not match after the switch, and this can also happen after changing the application interface.",
    "action": "Verify that the name matches the account logged in to the selected app or clone.Switch manually, check the profile, wait for the download, and handle customization or verification requests.On Instagram, also check for Meta confirmation."
  },
  "rateLimit": {
    "title": "The service is limiting attempts",
    "meaning": "The message indicates too many attempts or requests. It does not specify when the limit will be lifted.",
    "action": "Pause repeated retries, check the message in the app or service, and wait as instructed. Reduce task frequency before resuming."
  },
  "material": {
    "title": "The task could not obtain or transfer its media",
    "meaning": "The script could not retrieve the selected media or copy it onto the phone, so it could not use it in the task.",
    "action": "Check that the media selection contains usable files and that the original files still open. For transfer failures, also check the phone connection and free storage."
  },
  "file": {
    "title": "A file could not be accessed or saved",
    "meaning": "A required file may be missing, its location may be unwritable, or storage may be full. The original message identifies the failed operation.",
    "action": "Check the file or output folder named in the log, its permissions, and available disk space. Restore missing files or choose an accessible output folder."
  },
  "appStart": {
    "title": "The target app did not start normally",
    "meaning": "The script could not open the selected app and reach its expected starting screen.",
    "action": "Confirm the selected app or clone is installed and can open manually. Complete startup prompts, then verify the task uses the correct app."
  },
  "automation": {
    "title": "The task could not read the phone’s interface",
    "meaning": "The phone automation service did not return usable screen information. This differs from a single missing button and can involve the service or device connection.",
    "action": "Unlock the phone and check its connection. Stop other tasks on it, reconnect the device and try again. If it persists, keep the log for support."
  },
  "settings": {
    "title": "Required task input is missing or invalid",
    "meaning": "The script rejected a setting, empty value or unusable target list. Repeating the same task without changing its inputs is unlikely to help.",
    "action": "Use the original message to identify the field. Correct it in the task configuration and submit the corrected task; check URLs and required options."
  },
  "ui": {
    "title": "The expected screen or control was not available",
    "meaning": "The script could not find or interact with a button, field or page it expected. The page may still be loading, a popup may cover it, or the app layout may differ. This alone does not prove an account restriction.",
    "action": "Open the phone screen and compare it with the step named in the message. Dismiss prompts, wait for loading, and try the same step manually. If the layout differs, provide the app version and a screenshot with the log."
  },
  "timeout": {
    "title": "An operation took longer than allowed",
    "meaning": "The task stopped waiting for a response or operation. A slow page, stalled app, device connection or service can cause this; the message alone cannot distinguish them.",
    "action": "Check the last log entries to see what was waiting. Confirm the phone and relevant service respond normally before retrying, and check whether the action already completed."
  },
  "connection": {
    "title": "A connection or request failed",
    "meaning": "The script could not communicate with a required service. That may be a local phone service or a remote service; this does not necessarily mean the phone has no internet.",
    "action": "Check the address and request in the log. For a local device service, check the device connection; for a remote service, check network, proxy and service availability."
  },
  "unknown": {
    "title": "More details are needed to explain this failure",
    "meaning": "This message does not match a known explanation, or the task did not record a reason. A specific cause cannot be inferred reliably.",
    "action": "Read the final log entries and check the phone screen. If the cause remains unclear, send support the task ID, original message, log and steps already checked."
  }
}
export function helpFor(key){return messages[key] || messages.unknown}
export function statusLabel(row,now) { if (Number(row.status) === 4 && ['follow_back','follow','unfollow','view','like','favorite','comment','repost'].includes(row.script)) return 'Result unconfirmed'; if (Number(row.status) === 4 && row.script === 'boost_comment') return 'Action unconfirmed'; if (Number(row.status)===4 && row.script==='message') return 'Delivery unconfirmed'; return Number(row.status) === 0 ? (row.start * 1000 > now ? 'Scheduled' : 'Queued') : ['','Running','Succeeded','Failed'][row.status] ?? String(row.status) }

const scriptLabels = {
  follow:"Follow",repost:"Repose",super_marketing:"Campaigns",
  "post": "Publish",
  "view": "View of publication",
  "like": "Like publication",
  "favorite": "Preservation of publication",
  "comment": "New comment",
  "account_warmup": "Account warm-up",
  "match_accounts": "Match accounts",
  "profile": "Profile",
  "switch_account": "Switch account",
  "login": "Sign-in",
  "register": "Registry",
  "follow": "Follow from a list",
  "unfollow": "Unfollow from a list",
  "follow_back": "Follow back",
  "unfollow_all": "Unfollow everyone",
  "delete_post": "Delete publication",
  "scrapeUsers": "Collect users",
  "test": "Android Diagnostics",
  "install": "APK installation",
  "scrape_users": "Collect users",
  "auto_reply": "Automatic",
  "delete_reel": "Delete Reels",
  "custom_script": "Custom script",
  "privacy_settings": "Privacy settings",
  "boost_live": "Promotion of broadcasting",
  "message": "Direct messages from a list",
  "boost_comment": "Selected comment actions",
  "follow_suggested": "Subscribe to recommended",
  "superMarketing": "Campaigns",
  "unFollowAll": "Unfollow everyone",
  "postEdit": "Edit the post",
  "scrapeAdsCode": "Parsing Advertising Codes"
}
export function scriptLabel(name) { return scriptLabels[name] ?? name }

export async function copyParameters(invoke,row) {
  const response=await invoke('get_task_params',{taskId:row.id}).catch(()=>null)
  const value=response?.data ?? response
  if(value && typeof value==='object' && !Array.isArray(value))return value
  return row.config ?? await invoke('warmup_task_config',{id:row.id})
}

export function taskScriptLabel(row) {
  const label=scriptLabel(row.script)
  if(row.config?.post_action?.post?.code)return label+' · '+row.config.post_action.post.code
  if (['follow','unfollow'].includes(row.script)) {
    const job=row.config?.profile_action
    if(job?.recipient)return `@${job.target?.username || row.config?.username} → @${job.recipient}`
  }
  if (row.script==='switch_account' || row.script==='login' || row.script==='follow_back') {
    const username=(row.config?.login_target ?? row.config?.switch_target ?? row.config?.follow_back_target)?.username
    return typeof username==='string' && /^[a-zA-Z0-9._]{1,30}$/.test(username) ? label+' · @'+username : label
  }
  if (row.script!=='message') return label
  const config=row.config ?? {}
  const raw=Array.isArray(config.target_users)
    ? (config.target_users.length===1 ? config.target_users[0] : null)
    : config.target_user ?? config.target_username
  const recipient=typeof raw==='string' ? raw.trim().replace(/^@/,'') : ''
  return /^[a-zA-Z0-9._]{1,30}$/.test(recipient) ? label+' · @'+recipient : label
}


export function copySchedule(value) {
  const words=String(value ?? '').trim().split(/\s+/)
  return {scheduled:!!words[0],date:words.length>1 && /^\d{4}-\d{2}-\d{2}$/.test(words[0])?words[0]:'',time:words.at(-1).slice(0,5)}
}

export function hookWait(value) {
  const seconds=Number(value)
  return Number.isFinite(seconds) ? Math.min(600,Math.max(0,Math.floor(seconds))) : 0
}

export function taskDeviceLabel(phones, serial) {
  const device=phones.find(p=>p.real_serial===serial) || phones.find(p=>p.serial===serial)
  return device?.key || device?.real_serial || serial
}

export function creationSummary(result, phones) {
  const label = serial => taskDeviceLabel(phones, serial)
  if (!result.ids.length) {
    const reasons = result.failure_reasons ?? (result.errors || []).filter(message =>
      !(result.unavailable_devices || []).some(id => message.startsWith(id + ':'))
    )
    return ['The tasks were not created. Check the selected devices, accounts and script settings, then try again.', reasons.filter(Boolean).join('; ')].filter(Boolean).join(' ')
  }
  if (!result.errors?.length && !result.failed_devices?.length && !result.unavailable_devices?.length)
    return 'Tasks are in place: ' + result.ids.length
  const lines = ['Some tasks have not been created', 'Created ' + result.ids.length + ' task(s).']
  if (result.failed_devices?.length) lines.push('Mistake: ' + result.failed_devices.map(label).join(', '))
  if (result.unavailable_devices?.length) lines.push('No longer available: ' + result.unavailable_devices.map(label).join(', '))
  if (!result.failed_devices?.length && !result.unavailable_devices?.length) lines.push(...(result.errors || []))
  lines.push('Fix the problem above and run again. The tasks you\'ve created are saved, so a new launch will add to them.')
  return lines.join('\n')
}
