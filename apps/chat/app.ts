type Message = { number: number, author: string, body: string, preview: string }
type History = { messages: Message[], error: string }

function invalid(error: string): History {
  return { messages: [], error }
}

export function history(input: string): History {
  let data
  try {
    data = JSON.parse(input.replace(/^\uFEFF/, ""))
  } catch {
    return invalid("This file is not valid JSON.")
  }
  if (!data || !Array.isArray(data.messages) || !data.messages.length) {
    return invalid("Choose a JSON conversation with a nonempty messages array.")
  }
  if (data.messages.length > 4096) return invalid("Open up to 4,096 messages at a time.")
  const messages: Message[] = []
  for (let i = 0; i < data.messages.length; i++) {
    const item = data.messages[i]
    const number = i + 1
    if (!item || typeof item.content !== "string" || item.tool_calls || item.images || item.thinking) {
      return invalid(`Message ${number} needs plain text without images, tools or reasoning.`)
    }
    const author = item.role === "user" ? "You" : item.role === "assistant" ? "Assistant" :
      item.role === "system" ? "System" : ""
    if (!author) return invalid(`Message ${number} has an unsupported role.`)
    const body: string = item.content
    if (body.length > 16384 || body.includes("\u0000")) {
      return invalid(`Message ${number} must fit in 16,384 UTF-16 units and contain no null characters.`)
    }
    const preview = body.replace(/\s+/g, " ").trim().slice(0, 96).replace(/[\uD800-\uDBFF]$/, "")
    messages.push({ number, author, body, preview })
  }
  return { messages, error: "" }
}
