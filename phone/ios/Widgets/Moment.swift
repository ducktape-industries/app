import Foundation

/// The local date or clock a widget writes beside a name.
enum Moment {
  static func said(_ at: Double, now: Date = Date(), calendar: Calendar = .current, locale: Locale = .current) -> String {
    let date = Date(timeIntervalSince1970: at)
    let local = Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone)
    let clock = local.hour().minute()
    if calendar.isDate(date, inSameDayAs: now) { return date.formatted(clock) }
    if abs(date.timeIntervalSince(now)) < 6 * 24 * 60 * 60 { return date.formatted(clock.weekday(.abbreviated)) }
    return date.formatted(local.day().month(.abbreviated))
  }
}
