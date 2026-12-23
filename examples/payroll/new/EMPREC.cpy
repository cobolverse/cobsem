       01  EMP-REC.
           05  EMP-ID              PIC 9(5).
           05  EMP-NAME            PIC X(24).
           05  EMP-RATE            PIC 9(3)V99.
           05  EMP-HOURS           PIC 9(3).
           05  EMP-STATUS          PIC X.
               88  EMP-ACTIVE          VALUE "A" "L".
