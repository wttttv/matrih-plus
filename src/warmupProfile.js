const fields = {
  platform: 'platform',
  repost_probable: 'repost_probable',
  package: 'package',
  language: 'language',
  dialog_wait_time: 'dialog_wait_time',
  view_min: 'min_duration',
  view_max: 'max_duration',
  like: 'like_probable',
  follow: 'follow_probable',
  save: 'collect_probable',
  comment: 'comment_probable',
  browse: 'browse_mode',
  topic: 'topic',
  messages: 'comment',
  emoji: 'insert_emoji',
  scheduledTime: 'scheduledTime',
}

export function encodeProfile(form) {
  const output = Object.fromEntries(
    Object.entries(fields).map(([key, field]) => [field, form[key]]),
  )
  return {
    ...output,
    repost_probable: form.repost_probable ?? 0,
    generate_by_chatgpt: form.generate_by_chatgpt,
    chatgpt_settings: { ...form.chatgpt_settings },
    task_duration_min: form.minutes_min * 60,
    task_duration_max: form.minutes_max * 60,
    task_duration: Math.round((form.minutes_min + form.minutes_max) * 30),
    comment_order: form.sequential ? 'sequential' : 'random',
    comment_mode: form.reply ? 'reply_to_first' : 'post_comment',
    startOption: form.scheduled ? 'scheduled' : 'now',
  }
}

export function applyProfile(form, saved, manual = false) {
  if (!saved) return
  if (typeof saved.generate_by_chatgpt === 'boolean')
    form.generate_by_chatgpt = saved.generate_by_chatgpt
  for (const key of Object.keys(form.chatgpt_settings)) {
    if (typeof saved.chatgpt_settings?.[key] === 'string')
      form.chatgpt_settings[key] = saved.chatgpt_settings[key]
  }
  if (typeof saved.chatgpt_settings?.url !== 'string' && typeof saved.chatgpt_settings?.base_url === 'string')
    form.chatgpt_settings.url = saved.chatgpt_settings.base_url
  if (typeof saved.chatgpt_settings?.system_prompt !== 'string' && typeof saved.chatgpt_settings?.prompt === 'string')
    form.chatgpt_settings.system_prompt = saved.chatgpt_settings.prompt
  const values = {
    ...saved,
    follow_probable:
      saved.follow_probable ?? (manual ? form.follow : saved.floow_probable),
  }
  for (const [key, field] of Object.entries(fields)) {
    if (typeof values[field] === typeof form[key]) form[key] = values[field]
  }
  for (const [key, field] of [
    ['minutes_min', 'task_duration_min'],
    ['minutes_max', 'task_duration_max'],
  ]) {
    const seconds = values[field] ?? (manual ? undefined : values.task_duration)
    if (Number.isFinite(seconds)) form[key] = seconds / 60
  }
  if (values.comment_order)
    form.sequential = values.comment_order === 'sequential'
  if (values.comment_mode) form.reply = ['reply_to_first','reply_comment'].includes(values.comment_mode)
  if (values.startOption) form.scheduled = values.startOption === 'scheduled'
}

export function applySlotProfile(form, saved) {
  applyProfile(form, saved)
  function minutes(raw) {
    let value = Number(raw) / 60
    if (!Number.isFinite(value)) return 20
    while (value > 60 && value % 60 === 0) value /= 60
    return Math.min(60, Math.max(5, Math.round(value)))
  }
  const bounds = saved.task_duration_range ?? (
    saved.task_duration_min != null || saved.task_duration_max != null || saved.task_duration != null
      ? [minutes(saved.task_duration_min ?? saved.task_duration), minutes(saved.task_duration_max ?? saved.task_duration)]
      : null
  )
  if (Array.isArray(bounds)) [form.minutes_min, form.minutes_max] = bounds
  if (Array.isArray(saved.view_duration)) [form.view_min, form.view_max] = saved.view_duration
}

export function groupProfile(file, group) {
  const result = { ...file }
  for (const key of ['auto_train','train_start_time','min_duration','max_duration','task_duration','task_duration_min','task_duration_max','topic','comment','generate_by_chatgpt','chatgpt_settings','insert_emoji','comment_order','comment_mode','browse_mode','follow_probable','like_probable','collect_probable','comment_probable']) {
    if (group?.[key] == null) continue
    if (key === 'chatgpt_settings' && typeof group[key] === 'string') {
      try { result[key] = JSON.parse(group[key]) } catch { delete result[key] }
    } else result[key] = group[key]
  }
  return result
}

export function applyCopyProfile(form, snapshot) {
  applyProfile(form,snapshot)
  for(const [key,field] of Object.entries(fields)){
    if(Object.hasOwn(snapshot,field) && (field!=='comment'||typeof snapshot.comment!=='number'))form[key]=snapshot[field]
  }
  for(const [key,field] of [['minutes_min','task_duration_min'],['minutes_max','task_duration_max']]){
    const seconds=snapshot[field] ?? snapshot.task_duration
    if(seconds!==undefined && Number.isFinite(Number(seconds)))form[key]=Number(seconds)/60
  }
}
