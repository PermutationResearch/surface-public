VStack {
  Text("New request")
  TextField("Unit number", text: "unit")
  Button("Submit") { go("sent") }
}
