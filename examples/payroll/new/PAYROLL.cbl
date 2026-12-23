       IDENTIFICATION DIVISION.
       PROGRAM-ID. PAYROLL.
       ENVIRONMENT DIVISION.
       INPUT-OUTPUT SECTION.
       FILE-CONTROL.
           SELECT EMP-FILE ASSIGN TO "EMPFILE"
               ORGANIZATION IS SEQUENTIAL.
       DATA DIVISION.
       FILE SECTION.
       FD  EMP-FILE.
           COPY EMPREC.
       WORKING-STORAGE SECTION.
       01  END-OF-FILE-SW          PIC X VALUE "N".
       01  WS-GROSS                PIC 9(6)V99.
       01  WS-TOTAL                PIC 9(8)V99 VALUE ZERO.
       PROCEDURE DIVISION.
       MAIN-PARA.
           OPEN INPUT EMP-FILE
           PERFORM READ-NEXT-EMPLOYEE
           PERFORM PAY-EMP UNTIL END-OF-FILE-SW = "Y"
           CLOSE EMP-FILE
           DISPLAY "TOTAL " WS-TOTAL
           STOP RUN.
       PAY-EMP.
           IF EMP-STATUS = "A"
               EVALUATE TRUE
                   WHEN EMP-HOURS >= 40
                       COMPUTE WS-GROSS ROUNDED = EMP-RATE * 40
                           + EMP-RATE * 1.5 * (EMP-HOURS - 40)
                   WHEN OTHER
                       COMPUTE WS-GROSS = EMP-RATE * EMP-HOURS
               END-EVALUATE
               ADD WS-GROSS TO WS-TOTAL
           END-IF
           PERFORM READ-NEXT-EMPLOYEE.
       READ-NEXT-EMPLOYEE.
           READ EMP-FILE
               AT END MOVE "Y" TO END-OF-FILE-SW
           END-READ.
