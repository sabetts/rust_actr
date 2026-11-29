;;; Shared timing and JSON output for the lisp-native benchmark engine.
;;;
;;; Scenario files below define a setup function and a block function.  The
;;; block function returns a list of plists, one per measured trial, with at
;;; least :reset-ns, :setup-ns, :run-ns, :model-time, and :outcome.

(in-package :cl-user)

(defvar *bench-load-ns* nil)

(defstruct (bench-json-raw (:constructor bench-raw (text)))
  text)

(defun bench-now-ns ()
  (get-internal-real-time))

(defun bench-elapsed-ns (start)
  (round (* (- (get-internal-real-time) start) 1000000000)
         internal-time-units-per-second))

(defun bench-json-escape (text)
  (with-output-to-string (out)
    (loop for ch across text do
      (case ch
        (#\" (write-string "\\\"" out))
        (#\\ (write-string "\\\\" out))
        (#\Newline (write-string "\\n" out))
        (#\Return (write-string "\\r" out))
        (#\Tab (write-string "\\t" out))
        (t
         (if (< (char-code ch) 32)
             (format out "\\u~4,'0x" (char-code ch))
             (write-char ch out)))))))

(defun bench-json (value)
  (cond
    ((bench-json-raw-p value) (bench-json-raw-text value))
    ((eq value :false) "false")
    ((null value) "null")
    ((eq value t) "true")
    ((stringp value)
     (format nil "\"~a\"" (bench-json-escape value)))
    ((integerp value) (format nil "~d" value))
    ((floatp value)
     (format nil "~,9f" (coerce value 'double-float)))
    ((rationalp value)
     (format nil "~,9f" (coerce value 'double-float)))
    ((symbolp value)
     (bench-json (string-downcase (symbol-name value))))
    ((consp value)
     (format nil "[~{~a~^,~}]" (mapcar #'bench-json value)))
    (t
     (bench-json (princ-to-string value)))))

(defun bench-key-json (key)
  (bench-json
   (substitute #\_ #\-
               (if (keywordp key)
                   (string-downcase (symbol-name key))
                   (princ-to-string key)))))

(defun bench-json-object (plist)
  (let ((parts nil))
    (loop for (key value) on plist by #'cddr do
      (push (format nil "~a:~a" (bench-key-json key) (bench-json value))
            parts))
    (format nil "{~{~a~^,~}}" (nreverse parts))))

(defun bench-trial-json (trial)
  (bench-json-object trial))

(defun bench-json-array (items formatter)
  (format nil "[~{~a~^,~}]" (mapcar formatter items)))

(defun bench-sum (values)
  (reduce #'+ values :initial-value 0))

(defun bench-median (values)
  (if values
      (let* ((sorted (sort (copy-list values) #'<))
             (count (length sorted))
             (middle (floor count 2)))
        (if (oddp count)
            (nth middle sorted)
            (round (+ (nth (1- middle) sorted) (nth middle sorted)) 2)))
      0))

(defun bench-trial-field (trial key)
  (getf trial key))

(defun bench-trial-list (trials key)
  (loop for trial in trials collect (bench-trial-field trial key)))

(defun actr-bench-run (&key workload scenario model seed repeats warmup
                            load-ns setup block config)
  (funcall setup seed config)
  (set-parameter-value :v nil)

  (loop repeat warmup do (funcall block config))

  (let ((block-times nil)
        (run-totals nil)
        (setup-totals nil)
        (all-trials nil)
        (trial-count 0))
    (loop repeat repeats do
      (let* ((started (bench-now-ns))
             (trials (funcall block config))
             (block-ns (bench-elapsed-ns started)))
        (unless (plusp trial-count)
          (setf trial-count (length trials)))
        (push block-ns block-times)
        (push (bench-sum (bench-trial-list trials :run-ns)) run-totals)
        (push (bench-sum (bench-trial-list trials :setup-ns)) setup-totals)
        (setf all-trials (append all-trials trials))))

    (let* ((reset-times
             (loop for trial in all-trials
                   for value = (bench-trial-field trial :reset-ns)
                   when (and value (plusp value)) collect value))
           (trial-runs (bench-trial-list all-trials :run-ns))
           (model-times (bench-trial-list all-trials :model-time))
           (outcomes (bench-trial-list all-trials :outcome))
           (block-times (nreverse block-times))
           (run-totals (nreverse run-totals))
           (setup-totals (nreverse setup-totals))
           (record
             (list
              :engine "lisp-native"
              :kind "scenario"
              :workload workload
              :scenario scenario
              :model model
              :trials trial-count
              :seed (list (first seed) (second seed))
              :repeats repeats
              :warmup warmup
              :parity nil
              :load-ns load-ns
              :reset-ns reset-times
              :times-ns block-times
              :run-totals-ns run-totals
              :setup-totals-ns setup-totals
              :trial-runs-ns trial-runs
              :model-times model-times
              :outcomes outcomes
              :trial-details
              (bench-raw
               (bench-json-array all-trials #'bench-trial-json))
              :median-ns (bench-median block-times)
              :run-median-ns (bench-median run-totals)
              :trial-median-ns (bench-median trial-runs)
              :setup-median-ns (bench-median setup-totals)
              :min-ns (if block-times (apply #'min block-times) 0)
              :max-ns (if block-times (apply #'max block-times) 0)
              :mean-ns (if block-times
                           (round (bench-sum block-times) (length block-times))
                           0))))
      (format t "BENCH_JSON ~a~%" (bench-json-object record))
      (finish-output))))

(defun bench-set-seed (seed)
  (set-system-parameter-value :starting-parameters (list :seed seed))
  (set-parameter-value :v nil))

(defun bench-time-trial (reset-ns setup-ns run-ns outcome)
  (list :reset-ns reset-ns
        :setup-ns setup-ns
        :run-ns run-ns
        :model-time (get-time t)
        :outcome outcome))
