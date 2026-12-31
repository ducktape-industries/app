import Foundation

let iso = ISO8601DateFormatter()
let now = iso.date(from: "2026-12-31T01:39:00Z")!
var auckland = Calendar(identifier: .gregorian)
auckland.timeZone = TimeZone(identifier: "Pacific/Auckland")!

func check(_ utc: String, _ parts: [String], locale: String = "en_NZ@hours=h23") {
  let at = iso.date(from: utc)!.timeIntervalSince1970
  let label = Moment.said(at, now: now, calendar: auckland, locale: Locale(identifier: locale))
  for part in parts { precondition(label.contains(part), "Expected \(part) in \(label)") }
}

check("2027-01-02T21:00:00Z", ["Sun", "10:00"])
check("2027-01-03T16:00:00Z", ["Mon", "05:00"])
check("2027-01-04T10:00:00Z", ["Mon", "23:00"])
check("2027-01-04T10:37:00Z", ["Mon", "11:37", "PM"], locale: "en_US@hours=h12")
check("2027-01-04T10:37:00Z", ["월", "오후", "11:37"], locale: "ko_KR@hours=h12")
check("2026-12-31T04:00:00Z", ["17:00"])
check("2027-01-06T01:39:00Z", ["Jan", "6"])
