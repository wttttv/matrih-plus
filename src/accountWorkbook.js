// ISO date cells use the local offset at the
// value and at the Excel epoch. Numeric serial cells already have their value.
function accountDateSerial(value) {
  const date = new Date(value)
  date.setTime(date.getTime() + date.getTimezoneOffset() * 60000)
  const epoch = new Date(1899, 11, 30)
  const offset = (date.getTimezoneOffset() - epoch.getTimezoneOffset()) * 60000
  return (date.getTime() - (epoch.getTime() + offset)) / 86400000
}

async function readSheet(bytes, name, options = {}) {
  const { read, utils } = await import('xlsx')
  const book = read(new Uint8Array(bytes), { type: 'array', ...options })
  const sheet = book.Sheets[name ?? book.SheetNames[0]]
  if (!sheet)
    throw Error(name ? 'Sheet not found: ' + name : 'The workbook has no sheets')
  return utils.sheet_to_json(sheet, { defval: null })
}
async function writeSheet(rows, name) {
  const { write, utils } = await import('xlsx')
  const book = utils.book_new()
  utils.book_append_sheet(book, utils.json_to_sheet(rows), name)
  return Array.from(
    new Uint8Array(write(book, { type: 'array', bookType: 'xlsx' })),
  )
}
export async function encodeAccounts(rows, deviceIndex) {
  return writeSheet(
    rows.map((a) => ({
      id: a.id,
      email: a.email,
      pwd: a.pwd,
      username: a.username,
      platform: a.platform || '',
      packagename: a.packagename || '',
      device: a.device,
      device_index: deviceIndex(a.device) || 'offline',
      logined: a.logined,
      status: a.status,
      tags: a.tags.join(', '),
    })),
    'accounts',
  )
}
export async function decodeAccounts(bytes) {
  const rows = await readSheet(bytes, undefined, { matrihAccountImport: { dateSerial: accountDateSerial } })
  const text = (value) => (value == null ? null : String(value).trim() || null)
  return rows.map((row) => {
    const account = {}
    for (const key of ['email', 'pwd', 'username', 'device', 'packagename'])
      account[key] = text(row[key])
    for (const key of ['logined', 'status']) {
      const n = parseInt(row[key])
      account[key] = Number.isNaN(n) ? null : n
    }
    if (text(row.platform)) account.platform = text(row.platform).toLowerCase()
    if (Object.hasOwn(row, 'tags') || Object.hasOwn(row, 'tag')) {
      const tags = row.tags ?? row.tag
      account.tags = tags
        ? String(tags)
            .split(/[,，;\n]/)
            .map((t) => t.trim())
            .filter(Boolean)
        : []
    }
    return account
  })
}
const analyticsFields = [
  'username',
  'nickname',
  'followers',
  'following',
  'hearts',
  'videos',
  'friends',
  'userId',
  'createdAt',
]
export async function encodeAnalytics(rows) {
  return writeSheet(
    rows.map((row) =>
      Object.fromEntries(analyticsFields.map((k) => [k, row[k] ?? ''])),
    ),
    'analytics',
  )
}
export async function decodeAnalytics(bytes) {
  const rows = await readSheet(bytes, 'analytics')
  if (
    rows.length &&
    (!Object.hasOwn(rows[0], 'username') ||
      !Object.hasOwn(rows[0], 'followers'))
  )
    throw Error('Unknown Analytics Sheet Format')
  return rows
    .filter((row) => row.username)
    .map((row) => {
      const metric = {}
      for (const key of ['username', 'nickname', 'userId', 'createdAt'])
        metric[key] = row[key] == null ? null : String(row[key]).trim() || null
      for (const key of [
        'followers',
        'following',
        'hearts',
        'videos',
        'friends',
      ]) {
        const n = parseInt(String(row[key] ?? '').replace(/[,\s]/g, ''))
        metric[key] = Number.isFinite(n) ? n : null
      }
      return metric
    })
}
