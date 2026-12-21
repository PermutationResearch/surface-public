"""Superclasses of the platform's Throwable classes, so a guest catch of a base class matches its subclasses."""


def _tree(pairs):
    parents = {}
    for parent, children in pairs:
        for child in children.split():
            parents['L'+child+';'] = 'L'+parent+';'
    return parents


PARENTS = _tree([
    ('java/lang/Object', 'java/lang/Throwable'),
    ('java/lang/Throwable', 'java/lang/Exception java/lang/Error'),
    ('java/lang/Exception', '''java/lang/RuntimeException java/io/IOException java/lang/ReflectiveOperationException
        java/lang/InterruptedException java/lang/CloneNotSupportedException java/security/GeneralSecurityException
        java/text/ParseException java/util/concurrent/TimeoutException java/util/concurrent/ExecutionException
        java/net/URISyntaxException org/json/JSONException org/xmlpull/v1/XmlPullParserException
        org/xml/sax/SAXException android/util/AndroidException javax/xml/parsers/ParserConfigurationException
        java/util/zip/DataFormatException java/sql/SQLException'''),
    ('android/util/AndroidException', '''android/content/pm/PackageManager$NameNotFoundException android/os/RemoteException
        android/provider/Settings$SettingNotFoundException android/content/IntentSender$SendIntentException'''),
    ('android/os/RemoteException', 'android/os/DeadObjectException'),
    ('java/lang/RuntimeException', '''java/lang/NullPointerException java/lang/IllegalArgumentException
        java/lang/IllegalStateException java/lang/IndexOutOfBoundsException java/lang/ArithmeticException
        java/lang/ClassCastException java/lang/UnsupportedOperationException java/lang/SecurityException
        java/lang/NegativeArraySizeException java/lang/ArrayStoreException java/util/ConcurrentModificationException
        java/util/NoSuchElementException java/util/EmptyStackException java/util/MissingResourceException
        java/io/UncheckedIOException java/time/DateTimeException android/database/SQLException
        android/content/ActivityNotFoundException android/content/res/Resources$NotFoundException
        android/view/WindowManager$BadTokenException android/os/NetworkOnMainThreadException
        android/os/BadParcelableException android/util/AndroidRuntimeException java/lang/TypeNotPresentException
        java/lang/EnumConstantNotPresentException java/util/concurrent/RejectedExecutionException
        java/util/concurrent/CompletionException java/lang/IllegalMonitorStateException
        java/lang/reflect/UndeclaredThrowableException android/os/OperationCanceledException'''),
    ('java/lang/IllegalArgumentException', '''java/lang/NumberFormatException java/util/regex/PatternSyntaxException
        java/util/IllegalFormatException java/nio/charset/IllegalCharsetNameException
        java/nio/charset/UnsupportedCharsetException java/security/InvalidParameterException
        java/lang/IllegalThreadStateException'''),
    ('java/util/IllegalFormatException', '''java/util/MissingFormatArgumentException java/util/UnknownFormatConversionException
        java/util/IllegalFormatConversionException java/util/DuplicateFormatFlagsException
        java/util/FormatFlagsConversionMismatchException java/util/IllegalFormatPrecisionException
        java/util/MissingFormatWidthException java/util/IllegalFormatFlagsException java/util/IllegalFormatWidthException
        java/util/UnknownFormatFlagsException'''),
    ('java/lang/IllegalStateException', '''java/util/concurrent/CancellationException java/util/FormatterClosedException
        java/nio/InvalidMarkException'''),
    ('java/util/NoSuchElementException', 'java/util/InputMismatchException'),
    ('java/lang/IndexOutOfBoundsException', '''java/lang/ArrayIndexOutOfBoundsException
        java/lang/StringIndexOutOfBoundsException'''),
    ('java/lang/UnsupportedOperationException', 'java/nio/ReadOnlyBufferException'),
    ('java/time/DateTimeException', 'java/time/format/DateTimeParseException'),
    ('android/database/SQLException', 'android/database/sqlite/SQLiteException'),
    ('android/database/sqlite/SQLiteException', '''android/database/sqlite/SQLiteCantOpenDatabaseException
        android/database/sqlite/SQLiteConstraintException android/database/sqlite/SQLiteDatabaseCorruptException
        android/database/sqlite/SQLiteFullException android/database/sqlite/SQLiteDiskIOException
        android/database/sqlite/SQLiteReadOnlyDatabaseException android/database/sqlite/SQLiteDatabaseLockedException
        android/database/sqlite/SQLiteDoneException android/database/sqlite/SQLiteMisuseException
        android/database/sqlite/SQLiteAbortException android/database/sqlite/SQLiteBlobTooBigException'''),
    ('java/io/IOException', '''java/io/FileNotFoundException java/io/EOFException java/io/UnsupportedEncodingException
        java/net/MalformedURLException java/net/UnknownHostException java/net/SocketException
        java/io/InterruptedIOException java/net/ProtocolException java/net/UnknownServiceException
        java/util/zip/ZipException java/nio/charset/CharacterCodingException java/io/ObjectStreamException
        java/io/UTFDataFormatException java/io/SyncFailedException javax/net/ssl/SSLException
        java/nio/file/FileSystemException java/net/HttpRetryException'''),
    ('java/net/SocketException', 'java/net/ConnectException java/net/NoRouteToHostException java/net/BindException'),
    ('java/io/InterruptedIOException', 'java/net/SocketTimeoutException'),
    ('java/nio/charset/CharacterCodingException', 'java/nio/charset/MalformedInputException java/nio/charset/UnmappableCharacterException'),
    ('java/io/ObjectStreamException', 'java/io/InvalidClassException java/io/NotSerializableException java/io/StreamCorruptedException'),
    ('java/lang/ReflectiveOperationException', '''java/lang/ClassNotFoundException java/lang/NoSuchMethodException
        java/lang/NoSuchFieldException java/lang/IllegalAccessException java/lang/InstantiationException
        java/lang/reflect/InvocationTargetException'''),
    ('java/security/GeneralSecurityException', '''java/security/NoSuchAlgorithmException java/security/KeyException
        java/security/spec/InvalidKeySpecException java/security/InvalidAlgorithmParameterException
        java/security/SignatureException java/security/cert/CertificateException
        java/security/UnrecoverableKeyException java/security/KeyStoreException java/security/DigestException
        java/security/NoSuchProviderException javax/crypto/NoSuchPaddingException
        javax/crypto/BadPaddingException javax/crypto/IllegalBlockSizeException javax/crypto/ShortBufferException'''),
    ('java/security/KeyException', 'java/security/InvalidKeyException java/security/KeyManagementException'),
    ('javax/crypto/BadPaddingException', 'javax/crypto/AEADBadTagException'),
    ('java/lang/Error', '''java/lang/VirtualMachineError java/lang/AssertionError java/lang/LinkageError
        java/lang/ThreadDeath'''),
    ('java/lang/VirtualMachineError', 'java/lang/OutOfMemoryError java/lang/StackOverflowError java/lang/InternalError'),
    ('java/lang/LinkageError', '''java/lang/NoClassDefFoundError java/lang/UnsatisfiedLinkError
        java/lang/ExceptionInInitializerError java/lang/IncompatibleClassChangeError java/lang/VerifyError
        java/lang/ClassFormatError'''),
    ('java/lang/IncompatibleClassChangeError', '''java/lang/NoSuchMethodError java/lang/NoSuchFieldError
        java/lang/AbstractMethodError'''),
])
