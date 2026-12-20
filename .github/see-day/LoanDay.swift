import Foundation

enum LoanDay {
  static func words(_ text: String) -> [String] {
    text.lowercased().split { !$0.isLetter && !$0.isNumber }.map(String.init)
  }

  static func showsMonth(_ text: String) -> Bool {
    let terms = words(text)
    return zip(terms, terms.dropFirst()).contains { $0 == "may" && $1 == "2027" }
  }

  // Ignore days on the neighboring pages of the calendar.
  static func strength(_ text: String, forDay day: String, mayIsVisible: Bool) -> Int {
    let terms = words(text)
    if terms == [day] { return mayIsVisible ? 1 : 0 }
    guard let m = terms.firstIndex(of: "may"),
      terms.indices.contains(m + 1), terms[m + 1] == day
    else { return 0 }
    let numbers = terms.filter { !$0.isEmpty && $0.allSatisfy(\.isNumber) }
    if numbers == [day, "2027"] { return 3 }
    return mayIsVisible && numbers == [day] ? 2 : 0
  }
}
