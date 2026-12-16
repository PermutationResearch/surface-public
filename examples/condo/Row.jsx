const styles = StyleSheet.create({
  row: { flexDirection: "row", gap: 8, padding: 10 },
  label: { fontSize: 14, color: "#1c1915" },
});

export function TicketRow() {
  return (
    <>
      <View testID="row" style={[styles.row, { padding: 4 }]}>
        <Text testID="a" style={styles.label}>One</Text>
        <Text testID="b">Two</Text>
      </View>
      <Pressable
        testID="go"
        style={({ pressed }) => ({
          backgroundColor: pressed ? "#1f3a34" : "#c45c26",
          padding: 12,
        })}
      >
        <Text>Open</Text>
      </Pressable>
      <MapView />
    </>
  );
}
