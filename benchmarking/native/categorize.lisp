(in-package :cl-user)

(defparameter *bench-categorize-stims*
  '((-1.025 0.493 0.048 -0.666)
    (-0.172 -0.557 0.337 0.163)
    (-0.98 0.275 -0.005 -0.067)
    (-0.951 0.259 0.399 0.093)
    (-0.96 0.198 0.38 0.527)
    (0.665 -0.441 -0.508 -0.396)
    (-0.059 0.243 -0.602 0.624)
    (0.586 -0.511 0.381 -0.507)
    (0.823 -0.539 0.332 0.633)
    (0.823 -0.504 -0.487 0.776)
    (-1.114 -0.52 0.636 -0.028)
    (-0.154 -0.562 -0.043 0.057)
    (-0.856 0.197 0.241 0.007)
    (0.704 -0.287 -0.164 0.178)))

(defparameter *bench-categorize-slots* '(eh es nl mh))

(defun bench-categorize-setup (seed config)
  (declare (ignore config))
  (bench-set-seed seed))

(defun bench-categorize-trial (stim)
  (let ((reset-started (bench-now-ns)))
    (reset)
    (let ((reset-ns (bench-elapsed-ns reset-started))
          (setup-started (bench-now-ns)))
      (dolist (pair (permute-list (mapcar 'cons *bench-categorize-slots* stim)))
        (goal-focus-fct
         (list 'isa 'goal
               'state 'add-attribute
               'name (car pair)
               'value (cdr pair)))
        (run 20.0))
      (goal-focus-fct (list 'isa 'goal 'state 'categorize))
      (let ((setup-ns (bench-elapsed-ns setup-started))
            (run-started (bench-now-ns)))
        (run 20.0)
        (let* ((run-ns (bench-elapsed-ns run-started))
               (chunk (buffer-read 'imaginal))
               (answer (and chunk (chunk-slot-value-fct chunk 'category)))
               (outcome (if (numberp answer) answer nil)))
          (bench-time-trial reset-ns setup-ns run-ns outcome))))))

(defun bench-categorize-block (config)
  (declare (ignore config))
  (mapcar #'bench-categorize-trial *bench-categorize-stims*))
