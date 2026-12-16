// A photo feed written as an ordinary React Native screen: round avatars with
// story rings, square photos, line icons, bold names, and a like button that
// keeps its own state. Photo credits are in CREDITS.md.
import { useState } from "react";
import { AppRegistry, Image, Pressable, ScrollView, StyleSheet, Text, View } from "react-native";

const icons = {
  heart: require("./icons/heart.png"),
  liked: require("./icons/heart-red.png"),
  comment: require("./icons/comment.png"),
  send: require("./icons/send.png"),
  bookmark: require("./icons/bookmark.png"),
  more: require("./icons/more.png"),
  home: require("./icons/home.png"),
  search: require("./icons/search.png"),
  plus: require("./icons/plus.png"),
  play: require("./icons/play.png"),
};

const people = {
  maya: { name: "maya.r", avatar: require("./photos/coffee.jpg") },
  tomas: { name: "tomas_k", avatar: require("./photos/jungle.jpg") },
  ines: { name: "inès.b", avatar: require("./photos/flower.jpg") },
  jun: { name: "jun.park", avatar: require("./photos/street.jpg") },
  sol: { name: "sol.ana", avatar: require("./photos/field.jpg") },
  me: { name: "you", avatar: require("./photos/building.jpg") },
};

const posts = [
  {
    id: "lake",
    by: people.tomas,
    place: "Lago di Braies",
    photo: require("./photos/lake.jpg"),
    likes: 1204,
    caption: "Cold water, warm light.",
    comments: 48,
    age: "2 hours ago",
  },
  {
    id: "dunes",
    by: people.maya,
    place: "Erg Chebbi",
    photo: require("./photos/dunes.jpg"),
    likes: 862,
    caption: "Nothing but wind out here.",
    comments: 31,
    age: "5 hours ago",
  },
  {
    id: "cliffs",
    by: people.ines,
    place: "Étretat",
    photo: require("./photos/cliffs.jpg"),
    likes: 2310,
    caption: "The path ends where the sea starts.",
    comments: 97,
    age: "1 day ago",
  },
];

function Icon({ source }) {
  return <Image source={source} style={styles.icon} />;
}

function Story({ person }) {
  return (
    <View style={styles.story}>
      <View style={styles.ring}>
        <Image source={person.avatar} style={styles.storyAvatar} />
      </View>
      <Text style={styles.storyName}>{person.name}</Text>
    </View>
  );
}

function Post({ post }) {
  const [liked, setLiked] = useState(false);
  const likes = (post.likes + (liked ? 1 : 0)).toLocaleString("en-US");
  return (
    <View>
      <View style={styles.postHeader}>
        <Image source={post.by.avatar} style={styles.avatar} />
        <View style={styles.author}>
          <Text style={styles.name}>{post.by.name}</Text>
          <Text style={styles.place}>{post.place}</Text>
        </View>
        <Icon source={icons.more} />
      </View>
      <Image
        source={post.photo}
        style={styles.photo}
        accessibilityLabel={`Photo by ${post.by.name}`}
      />
      <View style={styles.actions}>
        <Pressable
          testID={`like-${post.id}`}
          accessibilityLabel={liked ? "Unlike" : "Like"}
          onPress={() => setLiked(!liked)}
        >
          <Icon source={liked ? icons.liked : icons.heart} />
        </Pressable>
        <Icon source={icons.comment} />
        <Icon source={icons.send} />
        <View style={styles.spacer} />
        <Icon source={icons.bookmark} />
      </View>
      <Text style={styles.likes}>{likes} likes</Text>
      <View style={styles.caption}>
        <Text style={styles.name}>{post.by.name}</Text>
        <Text style={styles.captionText}>{post.caption}</Text>
      </View>
      <Text style={styles.muted}>View all {post.comments} comments</Text>
      <Text style={styles.age}>{post.age}</Text>
    </View>
  );
}

function Feed() {
  return (
    <View style={styles.screen}>
      <View style={styles.header}>
        <Text style={styles.wordmark}>Lumen</Text>
        <View style={styles.headerIcons}>
          <Icon source={icons.heart} />
          <Icon source={icons.send} />
        </View>
      </View>
      <ScrollView style={styles.scroll}>
        <View style={styles.stories}>
          {[people.me, people.maya, people.tomas, people.ines, people.jun].map((person) => (
            <Story key={person.name} person={person} />
          ))}
        </View>
        <View style={styles.rule} />
        {posts.map((post) => (
          <Post key={post.id} post={post} />
        ))}
      </ScrollView>
      <View style={styles.rule} />
      <View style={styles.tabs}>
        <Icon source={icons.home} />
        <Icon source={icons.search} />
        <Icon source={icons.plus} />
        <Icon source={icons.play} />
        <Image source={people.me.avatar} style={styles.tabAvatar} />
      </View>
    </View>
  );
}

const INK = "#111111";
const MUTED = "#737373";

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: "#ffffff" },
  header: {
    flexDirection: "row",
    alignItems: "center",
    justifyContent: "space-between",
    height: 52,
    marginHorizontal: 12,
  },
  wordmark: { fontSize: 26, fontWeight: "700", color: INK },
  headerIcons: { flexDirection: "row", gap: 18 },
  icon: { width: 24, height: 24 },
  scroll: { flex: 1 },
  stories: {
    flexDirection: "row",
    justifyContent: "space-between",
    marginHorizontal: 8,
    marginVertical: 8,
  },
  story: { alignItems: "center", width: 70 },
  ring: {
    width: 66,
    height: 66,
    borderRadius: 33,
    borderWidth: 2,
    borderColor: "#e0457b",
    alignItems: "center",
    justifyContent: "center",
  },
  storyAvatar: { width: 56, height: 56, borderRadius: 28 },
  storyName: { fontSize: 11, color: INK, textAlign: "center", width: 70 },
  rule: { height: 1, backgroundColor: "#e6e6e6" },
  postHeader: {
    flexDirection: "row",
    alignItems: "center",
    gap: 8,
    marginHorizontal: 12,
    height: 56,
  },
  avatar: { width: 32, height: 32, borderRadius: 16 },
  author: { flex: 1 },
  name: { fontSize: 13, fontWeight: "600", color: INK },
  place: { fontSize: 11, color: INK },
  photo: { width: "100%", aspectRatio: 1 },
  actions: {
    flexDirection: "row",
    alignItems: "center",
    gap: 16,
    marginHorizontal: 12,
    height: 44,
  },
  spacer: { flex: 1 },
  likes: { fontSize: 13, fontWeight: "600", color: INK, marginHorizontal: 12 },
  caption: { flexDirection: "row", gap: 4, marginHorizontal: 12 },
  captionText: { flex: 1, fontSize: 13, color: INK },
  muted: { fontSize: 13, color: MUTED, marginHorizontal: 12 },
  age: { fontSize: 11, color: MUTED, marginHorizontal: 12, marginBottom: 10 },
  tabs: { flexDirection: "row", alignItems: "center", justifyContent: "space-around", height: 50 },
  tabAvatar: { width: 26, height: 26, borderRadius: 13 },
});

AppRegistry.registerComponent("Feed", () => Feed);
