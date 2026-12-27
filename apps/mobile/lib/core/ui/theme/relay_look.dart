/// A user-selectable colour palette.
enum RelayLook {
  fresh,
  sunset,
  pop;

  String get storedName => name;

  static RelayLook parse(String? value) =>
      RelayLook.values.where((look) => look.storedName == value).firstOrNull ??
      RelayLook.fresh;
}
