import assert from 'node:assert/strict'
import { readFile } from "node:fs/promises"
import { utils, write, read } from 'xlsx'
import {
  decodeAccounts,
  encodeAccounts,
  decodeAnalytics,
  encodeAnalytics,
} from '../src/accountWorkbook.js'

const book = utils.book_new()
const sheet = utils.aoa_to_sheet([
  [],
  [],
  ['username', 'username', 'tags', 'tag', 'status', 'logined', 'email'],
  [
    'first',
    'duplicate',
    '',
    'fallback',
    new Date('2020-01-01T00:00:00Z'),
    '22x',
    '',
  ],
  ['second', 'ignored', null, 'A， B;C\nD', 0, 0, 'fixture@example.test'],
])
sheet['!ref']='A3:G5'
utils.book_append_sheet(book, sheet, 'first')
utils.book_append_sheet(
  book,
  utils.aoa_to_sheet([['username'], ['ignored']]),
  'second',
)
const [first, second, ...extra] = await decodeAccounts(
  write(book, { bookType: 'xlsx', type: 'array' }),
)
assert.equal(extra.length, 0)
assert.equal(first.username, 'first')
assert.deepEqual(first.tags, [])
assert.equal(first.logined, 22)
assert.equal(first.status, 43831)
assert.deepEqual(second.tags, ['A', 'B', 'C', 'D'])
sheet['!ref']='A1:G5'
const unrecognized=await decodeAccounts(write(book,{type:'array',bookType:'xlsx'}))
assert.equal(unrecognized.length,3)
assert.ok(unrecognized.every(row=>row.username===null && row.email===null))
const blank = read(await encodeAccounts([], () => 1), { type: 'array' })
assert.deepEqual(utils.sheet_to_json(blank.Sheets.accounts, { header: 1 }), [])
const analytics = await decodeAnalytics(
  await encodeAnalytics([
    { username: 'sample', followers: 1234, nickname: 'Sample' },
  ]),
)
assert.equal(analytics[0].followers, 1234)
assert.equal(analytics[0].nickname, 'Sample')
console.log(
  'PASS XLSX sheet selection, duplicate headers, dates, tag precedence, empty export and analytics',
)

function accountWorkbookWithDate(date1904) {
  const book = utils.book_new()
  book.Workbook = { WBProps: { date1904 } }
  utils.book_append_sheet(book, utils.aoa_to_sheet([
    ['username', 'pwd', 'device', 'email', 'status'],
    ['sample', '_x005F_x0041_', new Date('2020-03-21T00:00:00Z'), '_x0041_', 42449],
  ], { cellDates: true }), 'accounts')
  return write(book, { type: 'array', bookType: 'xlsx', cellDates: true })
}

const previousZone = process.env.TZ
try {
  process.env.TZ = 'UTC'
  const fixtures = [false, true].map(accountWorkbookWithDate)
  for (const [zone, expected] of [['UTC', '43911'], ['Asia/Kamchatka', '43911.00041666667']]) {
    process.env.TZ = zone
    for (const bytes of fixtures) {
      const [imported] = await decodeAccounts(bytes)
      assert.equal(imported.pwd, '_x0041_')
      assert.equal(imported.email, 'A')
      assert.equal(imported.device, expected)
      assert.equal(imported.status, 42449)
    }
  }
} finally {
  if (previousZone === undefined) delete process.env.TZ
  else process.env.TZ = previousZone
}
console.log('PASS account XML string and date cells in both Excel calendars and time zones')

const lineEndings = await decodeAccounts(await readFile(new URL('./fixtures/account-line-endings.xlsx', import.meta.url)))
assert.deepEqual(lineEndings.map(row => row.pwd), Array(4).fill('one\r\ntwo'))
