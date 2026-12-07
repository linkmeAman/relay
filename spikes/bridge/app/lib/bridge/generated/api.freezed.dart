// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint, type=warning, deprecated_member_use, deprecated_member_use_from_same_package
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'api.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// dart format off
T _$identity<T>(T value) => value;
/// @nodoc
mixin _$BridgeError {

 String get code; String get message;
/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$BridgeErrorCopyWith<BridgeError> get copyWith => _$BridgeErrorCopyWithImpl<BridgeError>(this as BridgeError, _$identity);



@override
bool operator ==(Object other) {
  final _this = this as BridgeError;
  return identical(this, other) || (other.runtimeType == runtimeType&&other is BridgeError&&(identical(other.code, _this.code) || other.code == _this.code)&&(identical(other.message, _this.message) || other.message == _this.message));
}


@override
int get hashCode {
  final _this = this as BridgeError;
  return Object.hash(runtimeType,_this.code,_this.message);
}

@override
String toString() {
  final _this = this as BridgeError;
  return 'BridgeError(code: ${_this.code}, message: ${_this.message})';
}


}

/// @nodoc
abstract mixin class $BridgeErrorCopyWith<$Res>  {
  factory $BridgeErrorCopyWith(BridgeError value, $Res Function(BridgeError) _then) = _$BridgeErrorCopyWithImpl;
@useResult
$Res call({
 String code, String message
});




}
/// @nodoc
class _$BridgeErrorCopyWithImpl<$Res>
    implements $BridgeErrorCopyWith<$Res> {
  _$BridgeErrorCopyWithImpl(this._self, this._then);

  final BridgeError _self;
  final $Res Function(BridgeError) _then;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@pragma('vm:prefer-inline') @override $Res call({Object? code = null,Object? message = null,}) {
  return _then(_self.copyWith(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as String,message: null == message ? _self.message : message // ignore: cast_nullable_to_non_nullable
as String,
  ));
}

}


/// Adds pattern-matching-related methods to [BridgeError].
extension BridgeErrorPatterns on BridgeError {
/// A variant of `map` that fallback to returning `orElse`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeMap<TResult extends Object?>({TResult Function( BridgeError_InvalidState value)?  invalidState,TResult Function( BridgeError_RuntimeFailure value)?  runtimeFailure,TResult Function( BridgeError_StorageFailure value)?  storageFailure,TResult Function( BridgeError_InternalPanic value)?  internalPanic,required TResult orElse(),}){
final _that = this;
switch (_that) {
case BridgeError_InvalidState() when invalidState != null:
return invalidState(_that);case BridgeError_RuntimeFailure() when runtimeFailure != null:
return runtimeFailure(_that);case BridgeError_StorageFailure() when storageFailure != null:
return storageFailure(_that);case BridgeError_InternalPanic() when internalPanic != null:
return internalPanic(_that);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// Callbacks receives the raw object, upcasted.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case final Subclass2 value:
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult map<TResult extends Object?>({required TResult Function( BridgeError_InvalidState value)  invalidState,required TResult Function( BridgeError_RuntimeFailure value)  runtimeFailure,required TResult Function( BridgeError_StorageFailure value)  storageFailure,required TResult Function( BridgeError_InternalPanic value)  internalPanic,}){
final _that = this;
switch (_that) {
case BridgeError_InvalidState():
return invalidState(_that);case BridgeError_RuntimeFailure():
return runtimeFailure(_that);case BridgeError_StorageFailure():
return storageFailure(_that);case BridgeError_InternalPanic():
return internalPanic(_that);}
}
/// A variant of `map` that fallback to returning `null`.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case final Subclass value:
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? mapOrNull<TResult extends Object?>({TResult? Function( BridgeError_InvalidState value)?  invalidState,TResult? Function( BridgeError_RuntimeFailure value)?  runtimeFailure,TResult? Function( BridgeError_StorageFailure value)?  storageFailure,TResult? Function( BridgeError_InternalPanic value)?  internalPanic,}){
final _that = this;
switch (_that) {
case BridgeError_InvalidState() when invalidState != null:
return invalidState(_that);case BridgeError_RuntimeFailure() when runtimeFailure != null:
return runtimeFailure(_that);case BridgeError_StorageFailure() when storageFailure != null:
return storageFailure(_that);case BridgeError_InternalPanic() when internalPanic != null:
return internalPanic(_that);case _:
  return null;

}
}
/// A variant of `when` that fallback to an `orElse` callback.
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return orElse();
/// }
/// ```

@optionalTypeArgs TResult maybeWhen<TResult extends Object?>({TResult Function( String code,  String message)?  invalidState,TResult Function( String code,  String message)?  runtimeFailure,TResult Function( String code,  String message)?  storageFailure,TResult Function( String code,  String message)?  internalPanic,required TResult orElse(),}) {final _that = this;
switch (_that) {
case BridgeError_InvalidState() when invalidState != null:
return invalidState(_that.code,_that.message);case BridgeError_RuntimeFailure() when runtimeFailure != null:
return runtimeFailure(_that.code,_that.message);case BridgeError_StorageFailure() when storageFailure != null:
return storageFailure(_that.code,_that.message);case BridgeError_InternalPanic() when internalPanic != null:
return internalPanic(_that.code,_that.message);case _:
  return orElse();

}
}
/// A `switch`-like method, using callbacks.
///
/// As opposed to `map`, this offers destructuring.
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case Subclass2(:final field2):
///     return ...;
/// }
/// ```

@optionalTypeArgs TResult when<TResult extends Object?>({required TResult Function( String code,  String message)  invalidState,required TResult Function( String code,  String message)  runtimeFailure,required TResult Function( String code,  String message)  storageFailure,required TResult Function( String code,  String message)  internalPanic,}) {final _that = this;
switch (_that) {
case BridgeError_InvalidState():
return invalidState(_that.code,_that.message);case BridgeError_RuntimeFailure():
return runtimeFailure(_that.code,_that.message);case BridgeError_StorageFailure():
return storageFailure(_that.code,_that.message);case BridgeError_InternalPanic():
return internalPanic(_that.code,_that.message);}
}
/// A variant of `when` that fallback to returning `null`
///
/// It is equivalent to doing:
/// ```dart
/// switch (sealedClass) {
///   case Subclass(:final field):
///     return ...;
///   case _:
///     return null;
/// }
/// ```

@optionalTypeArgs TResult? whenOrNull<TResult extends Object?>({TResult? Function( String code,  String message)?  invalidState,TResult? Function( String code,  String message)?  runtimeFailure,TResult? Function( String code,  String message)?  storageFailure,TResult? Function( String code,  String message)?  internalPanic,}) {final _that = this;
switch (_that) {
case BridgeError_InvalidState() when invalidState != null:
return invalidState(_that.code,_that.message);case BridgeError_RuntimeFailure() when runtimeFailure != null:
return runtimeFailure(_that.code,_that.message);case BridgeError_StorageFailure() when storageFailure != null:
return storageFailure(_that.code,_that.message);case BridgeError_InternalPanic() when internalPanic != null:
return internalPanic(_that.code,_that.message);case _:
  return null;

}
}

}

/// @nodoc


class BridgeError_InvalidState extends BridgeError {
  const BridgeError_InvalidState({required this.code, required this.message}): super._();
  

@override final  String code;
@override final  String message;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$BridgeError_InvalidStateCopyWith<BridgeError_InvalidState> get copyWith => _$BridgeError_InvalidStateCopyWithImpl<BridgeError_InvalidState>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is BridgeError_InvalidState&&(identical(other.code, code) || other.code == code)&&(identical(other.message, message) || other.message == message));
}


@override
int get hashCode {
    return Object.hash(runtimeType,code,message);
}

@override
String toString() {
    return 'BridgeError.invalidState(code: $code, message: $message)';
}


}

/// @nodoc
abstract mixin class $BridgeError_InvalidStateCopyWith<$Res> implements $BridgeErrorCopyWith<$Res> {
  factory $BridgeError_InvalidStateCopyWith(BridgeError_InvalidState value, $Res Function(BridgeError_InvalidState) _then) = _$BridgeError_InvalidStateCopyWithImpl;
@override @useResult
$Res call({
 String code, String message
});




}
/// @nodoc
class _$BridgeError_InvalidStateCopyWithImpl<$Res>
    implements $BridgeError_InvalidStateCopyWith<$Res> {
  _$BridgeError_InvalidStateCopyWithImpl(this._self, this._then);

  final BridgeError_InvalidState _self;
  final $Res Function(BridgeError_InvalidState) _then;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @pragma('vm:prefer-inline') $Res call({Object? code = null,Object? message = null,}) {
  return _then(BridgeError_InvalidState(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as String,message: null == message ? _self.message : message // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc


class BridgeError_RuntimeFailure extends BridgeError {
  const BridgeError_RuntimeFailure({required this.code, required this.message}): super._();
  

@override final  String code;
@override final  String message;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$BridgeError_RuntimeFailureCopyWith<BridgeError_RuntimeFailure> get copyWith => _$BridgeError_RuntimeFailureCopyWithImpl<BridgeError_RuntimeFailure>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is BridgeError_RuntimeFailure&&(identical(other.code, code) || other.code == code)&&(identical(other.message, message) || other.message == message));
}


@override
int get hashCode {
    return Object.hash(runtimeType,code,message);
}

@override
String toString() {
    return 'BridgeError.runtimeFailure(code: $code, message: $message)';
}


}

/// @nodoc
abstract mixin class $BridgeError_RuntimeFailureCopyWith<$Res> implements $BridgeErrorCopyWith<$Res> {
  factory $BridgeError_RuntimeFailureCopyWith(BridgeError_RuntimeFailure value, $Res Function(BridgeError_RuntimeFailure) _then) = _$BridgeError_RuntimeFailureCopyWithImpl;
@override @useResult
$Res call({
 String code, String message
});




}
/// @nodoc
class _$BridgeError_RuntimeFailureCopyWithImpl<$Res>
    implements $BridgeError_RuntimeFailureCopyWith<$Res> {
  _$BridgeError_RuntimeFailureCopyWithImpl(this._self, this._then);

  final BridgeError_RuntimeFailure _self;
  final $Res Function(BridgeError_RuntimeFailure) _then;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @pragma('vm:prefer-inline') $Res call({Object? code = null,Object? message = null,}) {
  return _then(BridgeError_RuntimeFailure(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as String,message: null == message ? _self.message : message // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc


class BridgeError_StorageFailure extends BridgeError {
  const BridgeError_StorageFailure({required this.code, required this.message}): super._();
  

@override final  String code;
@override final  String message;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$BridgeError_StorageFailureCopyWith<BridgeError_StorageFailure> get copyWith => _$BridgeError_StorageFailureCopyWithImpl<BridgeError_StorageFailure>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is BridgeError_StorageFailure&&(identical(other.code, code) || other.code == code)&&(identical(other.message, message) || other.message == message));
}


@override
int get hashCode {
    return Object.hash(runtimeType,code,message);
}

@override
String toString() {
    return 'BridgeError.storageFailure(code: $code, message: $message)';
}


}

/// @nodoc
abstract mixin class $BridgeError_StorageFailureCopyWith<$Res> implements $BridgeErrorCopyWith<$Res> {
  factory $BridgeError_StorageFailureCopyWith(BridgeError_StorageFailure value, $Res Function(BridgeError_StorageFailure) _then) = _$BridgeError_StorageFailureCopyWithImpl;
@override @useResult
$Res call({
 String code, String message
});




}
/// @nodoc
class _$BridgeError_StorageFailureCopyWithImpl<$Res>
    implements $BridgeError_StorageFailureCopyWith<$Res> {
  _$BridgeError_StorageFailureCopyWithImpl(this._self, this._then);

  final BridgeError_StorageFailure _self;
  final $Res Function(BridgeError_StorageFailure) _then;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @pragma('vm:prefer-inline') $Res call({Object? code = null,Object? message = null,}) {
  return _then(BridgeError_StorageFailure(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as String,message: null == message ? _self.message : message // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

/// @nodoc


class BridgeError_InternalPanic extends BridgeError {
  const BridgeError_InternalPanic({required this.code, required this.message}): super._();
  

@override final  String code;
@override final  String message;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @JsonKey(includeFromJson: false, includeToJson: false)
@pragma('vm:prefer-inline')
$BridgeError_InternalPanicCopyWith<BridgeError_InternalPanic> get copyWith => _$BridgeError_InternalPanicCopyWithImpl<BridgeError_InternalPanic>(this, _$identity);



@override
bool operator ==(Object other) {
    return identical(this, other) || (other.runtimeType == runtimeType&&other is BridgeError_InternalPanic&&(identical(other.code, code) || other.code == code)&&(identical(other.message, message) || other.message == message));
}


@override
int get hashCode {
    return Object.hash(runtimeType,code,message);
}

@override
String toString() {
    return 'BridgeError.internalPanic(code: $code, message: $message)';
}


}

/// @nodoc
abstract mixin class $BridgeError_InternalPanicCopyWith<$Res> implements $BridgeErrorCopyWith<$Res> {
  factory $BridgeError_InternalPanicCopyWith(BridgeError_InternalPanic value, $Res Function(BridgeError_InternalPanic) _then) = _$BridgeError_InternalPanicCopyWithImpl;
@override @useResult
$Res call({
 String code, String message
});




}
/// @nodoc
class _$BridgeError_InternalPanicCopyWithImpl<$Res>
    implements $BridgeError_InternalPanicCopyWith<$Res> {
  _$BridgeError_InternalPanicCopyWithImpl(this._self, this._then);

  final BridgeError_InternalPanic _self;
  final $Res Function(BridgeError_InternalPanic) _then;

/// Create a copy of BridgeError
/// with the given fields replaced by the non-null parameter values.
@override @pragma('vm:prefer-inline') $Res call({Object? code = null,Object? message = null,}) {
  return _then(BridgeError_InternalPanic(
code: null == code ? _self.code : code // ignore: cast_nullable_to_non_nullable
as String,message: null == message ? _self.message : message // ignore: cast_nullable_to_non_nullable
as String,
  ));
}


}

// dart format on
